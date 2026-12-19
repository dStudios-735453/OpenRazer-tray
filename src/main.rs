//! OpenRazer tray app: control panel and StatusNotifierItem icon for devices
//! managed by the OpenRazer daemon.
//!
//! The process is split into three parts:
//!
//! * the `eframe` window (`app`),
//! * a StatusNotifierItem tray service (`tray`),
//! * a background worker owning the blocking OpenRazer D-Bus connection
//!   (`worker`).
//!
//! The window, tray and worker only talk through the shared snapshot in
//! `model` and the command channel created below. Device capabilities come
//! from the daemon's introspection data (`capabilities`), so unsupported
//! controls are never shown.

mod app;
mod autostart;
mod capabilities;
mod dbus;
mod icon;
mod model;
mod notify;
mod theme;
mod tray;
mod worker;

use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;
use ksni::blocking::TrayMethods as _;

use crate::app::ControlApp;
use crate::dbus::DEVICE_ROOT;
use crate::model::{Command, Shared, SharedState};
use crate::notify::Notifier;
use crate::tray::TrayApp;

const DEFAULT_POLL_SECONDS: u64 = 30;
const MIN_POLL_SECONDS: u64 = 5;
const MAX_POLL_SECONDS: u64 = 60 * 60;

/// Window/taskbar icon, rasterized from `pkg_mgr/snap/icon.svg` (the same
/// artwork as `assets/openrazer-tray.svg`).
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/openrazer-tray.png");

struct Config {
    /// Explicit D-Bus object path of the device.
    path: Option<String>,
    poll: Duration,
    /// Start with the control panel hidden; used by the autostart entry so
    /// login only creates the tray icon.
    hidden: bool,
}

impl Config {
    /// Parse `std::env::args().skip(1)`.
    ///
    /// Returns `Ok(None)` when the arguments only asked for `--help` or
    /// `--version`.
    fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Option<Self>, String> {
        // Let `--poll=60` behave like `--poll 60`.
        let mut flattened = Vec::new();
        for arg in args {
            match arg.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => {
                    flattened.push(flag.to_string());
                    flattened.push(value.to_string());
                }
                _ => flattened.push(arg),
            }
        }

        let mut path: Option<String> = None;
        let mut serial: Option<String> = None;
        let mut poll = DEFAULT_POLL_SECONDS;
        let mut hidden = false;
        let mut index = 0;

        while index < flattened.len() {
            let flag = flattened[index].clone();
            index += 1;

            let mut value = || -> Result<String, String> {
                let value = flattened
                    .get(index)
                    .cloned()
                    .ok_or_else(|| format!("{flag} needs a value"))?;
                index += 1;
                Ok(value)
            };

            match flag.as_str() {
                "-h" | "--help" => {
                    print_help();
                    return Ok(None);
                }
                "-V" | "--version" => {
                    println!("openrazer-tray {}", env!("CARGO_PKG_VERSION"));
                    return Ok(None);
                }
                "--hidden" => hidden = true,
                "--path" => path = Some(normalize_path(&value()?)?),
                "--serial" => serial = Some(normalize_serial(&value()?)?),
                "--poll" => {
                    let raw = value()?;
                    let seconds: u64 = raw
                        .parse()
                        .map_err(|_| format!("invalid poll interval {raw:?}"))?;
                    if !(MIN_POLL_SECONDS..=MAX_POLL_SECONDS).contains(&seconds) {
                        return Err(format!(
                            "poll interval must be between {MIN_POLL_SECONDS} and \
                             {MAX_POLL_SECONDS} seconds"
                        ));
                    }
                    poll = seconds;
                }
                other if other.starts_with('-') => {
                    return Err(format!("unknown option {other:?}"));
                }
                other => return Err(format!("unexpected argument {other:?}")),
            }
        }

        let path = match (path, serial) {
            (Some(_), Some(_)) => {
                return Err("use either --path or --serial, not both".to_string());
            }
            (Some(path), None) => Some(path),
            (None, Some(serial)) => Some(format!("{DEVICE_ROOT}/{serial}")),
            (None, None) => None,
        };

        Ok(Some(Self {
            path,
            poll: Duration::from_secs(poll),
            hidden,
        }))
    }
}

fn normalize_path(raw: &str) -> Result<String, String> {
    let path = raw.trim().trim_end_matches('/');
    if path.is_empty() {
        return Err("--path must not be empty".to_string());
    }
    if !path.starts_with('/') {
        return Err(format!(
            "--path must be an absolute D-Bus object path such as {DEVICE_ROOT}/<serial>"
        ));
    }
    Ok(path.to_string())
}

fn normalize_serial(raw: &str) -> Result<String, String> {
    let serial = raw.trim();
    if serial.is_empty() {
        return Err("--serial must not be empty".to_string());
    }
    if serial.contains('/') {
        return Err(format!(
            "--serial must be a bare serial; use --path for {DEVICE_ROOT}/..."
        ));
    }
    Ok(serial.to_string())
}

fn print_help() {
    println!(
        "\
openrazer-tray {version}
Tray control panel for devices managed by the OpenRazer daemon.

USAGE:
    openrazer-tray [OPTIONS]

OPTIONS:
    --path <PATH>      D-Bus object path of the device
    --serial <SERIAL>  Shortcut for --path {root}/<SERIAL>
    --poll <SECONDS>   Poll interval, {min}-{max} seconds (default {default})
    --hidden           Start with the control panel hidden in the tray
    -h, --help         Print this help
    -V, --version      Print the version

A device is auto-discovered under {root} when neither
--path nor --serial is given; when several devices are present, the panel
also offers a device picker. On a Wayland session the app runs through
XWayland so the window can hide to the tray; set
OPENRAZER_TRAY_NATIVE_WAYLAND=1 to keep native Wayland.",
        version = env!("CARGO_PKG_VERSION"),
        root = DEVICE_ROOT,
        min = MIN_POLL_SECONDS,
        max = MAX_POLL_SECONDS,
        default = DEFAULT_POLL_SECONDS,
    );
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("openrazer-tray: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Prefer X11 (XWayland) on a Wayland session.
///
/// winit's Wayland backend cannot hide a window (`set_visible` is a no-op) and
/// cannot raise or focus it again (`focus_window` is a no-op), so
/// close-to-tray and reopening from the tray only work through X11. XWayland is
/// available in essentially every Wayland desktop, and the window still looks
/// native.
fn prefer_x11() {
    let is_set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());

    if is_set("WAYLAND_DISPLAY") && is_set("DISPLAY") && !is_set("OPENRAZER_TRAY_NATIVE_WAYLAND") {
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::remove_var("WAYLAND_SOCKET");
        eprintln!(
            "openrazer-tray: using XWayland so the window can hide to and reopen from the \
             tray; set OPENRAZER_TRAY_NATIVE_WAYLAND=1 to keep native Wayland (the window \
             can then only be minimized, not reopened)"
        );
    }
}

fn in_flatpak() -> bool {
    std::env::var_os("FLATPAK_ID").is_some()
        || std::env::var_os("FLATPAK_SANDBOX_DIR").is_some()
        || std::path::Path::new("/.flatpak-info").exists()
}

fn run() -> Result<(), String> {
    prefer_x11();

    let config = match Config::parse(std::env::args().skip(1)) {
        Ok(Some(config)) => config,
        Ok(None) => return Ok(()),
        Err(err) => {
            eprintln!("openrazer-tray: {err}");
            eprintln!("Try --help for usage.");
            std::process::exit(2);
        }
    };

    let shared: Shared = Arc::new(Mutex::new(SharedState::new()));
    let (commands_tx, commands_rx) = mpsc::channel::<Command>();
    let notifier = Notifier::new();
    let open_requested = Arc::new(AtomicBool::new(false));

    worker::spawn(
        shared.clone(),
        commands_rx,
        config.path.clone(),
        config.poll,
        notifier.clone(),
    );

    let tray = TrayApp::new(
        shared.clone(),
        commands_tx.clone(),
        open_requested.clone(),
        notifier.waker(),
    );
    // Start the tray service in the background. Inside Flatpak the app cannot
    // own the generated `org.kde.StatusNotifierItem-<pid>-<n>` bus name, so
    // register with the connection's unique name instead. A missing tray host
    // only disables the tray icon; the control panel still works.
    let tray_result = if in_flatpak() {
        tray.disable_dbus_name(true).spawn()
    } else {
        tray.spawn()
    };
    let tray_handle = match tray_result {
        Ok(handle) => {
            notifier.attach_tray(handle.clone());
            Some(handle)
        }
        Err(err) => {
            eprintln!("openrazer-tray: tray service unavailable: {err}");
            None
        }
    };

    let icon = eframe::icon_data::from_png_bytes(APP_ICON_PNG)
        .map_err(|err| format!("cannot decode the embedded app icon: {err}"))?;

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("openrazer-tray")
            .with_title("OpenRazer Tray")
            .with_icon(icon)
            .with_inner_size([520.0, 880.0])
            .with_min_inner_size([440.0, 560.0])
            .with_visible(!config.hidden),
        // eframe 0.38 defaults to wgpu; the glow backend keeps the binary small.
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    let result = eframe::run_native(
        "openrazer-tray",
        options,
        Box::new(move |cc| {
            Ok(Box::new(ControlApp::new(
                cc,
                shared,
                commands_tx,
                open_requested,
                notifier,
            )))
        }),
    );

    if let Some(handle) = tray_handle {
        handle.shutdown().wait();
    }

    result.map_err(|err| format!("the control panel stopped: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<Config>, String> {
        Config::parse(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn defaults_to_auto_discovery_and_thirty_seconds() {
        let config = parse(&[]).unwrap().unwrap();
        assert_eq!(config.path, None);
        assert_eq!(config.poll, Duration::from_secs(30));
        assert!(!config.hidden);
    }

    #[test]
    fn serial_builds_the_device_path() {
        let config = parse(&["--serial", "MR123"]).unwrap().unwrap();
        assert_eq!(config.path.as_deref(), Some("/org/razer/device/MR123"));
    }

    #[test]
    fn accepts_an_explicit_path_and_inline_values() {
        let config = parse(&["--path=/org/razer/device/X", "--poll=120"])
            .unwrap()
            .unwrap();
        assert_eq!(config.path.as_deref(), Some("/org/razer/device/X"));
        assert_eq!(config.poll, Duration::from_secs(120));
    }

    #[test]
    fn accepts_hidden_startup() {
        let config = parse(&["--hidden", "--poll=120"]).unwrap().unwrap();
        assert!(config.hidden);
        assert_eq!(config.poll, Duration::from_secs(120));
    }

    #[test]
    fn rejects_out_of_range_poll_intervals() {
        assert!(parse(&["--poll", "0"]).is_err());
        assert!(parse(&["--poll", "4"]).is_err());
        assert!(parse(&["--poll", "3601"]).is_err());
        assert!(parse(&["--poll", "not-a-number"]).is_err());
    }

    #[test]
    fn rejects_missing_or_conflicting_arguments() {
        assert!(parse(&["--poll"]).is_err());
        assert!(parse(&["--path", "/a", "--serial", "b"]).is_err());
        assert!(parse(&["--path", "relative"]).is_err());
        assert!(parse(&["--serial", "/org/razer/device/x"]).is_err());
        assert!(parse(&["--bogus"]).is_err());
    }

    #[test]
    fn help_and_version_stop_without_a_config() {
        assert!(parse(&["--help"]).unwrap().is_none());
        assert!(parse(&["-V"]).unwrap().is_none());
    }

    #[test]
    fn embedded_window_icon_decodes() {
        let icon = eframe::icon_data::from_png_bytes(APP_ICON_PNG).unwrap();
        assert_eq!(icon.width, 512);
        assert_eq!(icon.height, 512);
        assert_eq!(icon.rgba.len(), 512 * 512 * 4);
    }

    #[test]
    fn snap_icon_matches_the_shared_icon() {
        assert_eq!(
            include_bytes!("../assets/openrazer-tray.svg"),
            include_bytes!("../pkg_mgr/snap/icon.svg"),
            "pkg_mgr/snap/icon.svg and assets/openrazer-tray.svg must stay identical"
        );
    }
}
