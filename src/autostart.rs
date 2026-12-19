//! XDG autostart entry management for the "Start automatically at login"
//! setting.
//!
//! The app is a tray application, so the generated entry starts the binary
//! with `--hidden`: the tray icon is created and the control panel stays out
//! of the way until it is opened from the tray.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const ENTRY_NAME: &str = "openrazer-tray.desktop";
const FLATPAK_APP_ID: &str = "org.dStudios.OpenRazerTray";

fn env_path(name: &str) -> Option<PathBuf> {
    let value = std::env::var_os(name)?;
    if value.is_empty() {
        return None;
    }
    let path = PathBuf::from(value);
    path.is_absolute().then_some(path)
}

fn resolve_config_dir(
    is_snap: bool,
    snap_real_home: Option<&Path>,
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    // Strict snaps replace HOME and XDG_CONFIG_HOME with private directories.
    // The host home is available as SNAP_REAL_HOME when the autostart
    // personal-files plug is connected.
    if is_snap {
        if let Some(real_home) = snap_real_home.filter(|path| path.is_absolute()) {
            return Some(real_home.join(".config"));
        }
    }
    if let Some(config_home) = xdg_config_home.filter(|path| path.is_absolute()) {
        return Some(config_home.to_path_buf());
    }
    home.filter(|path| path.is_absolute())
        .map(|path| path.join(".config"))
}

fn config_dir() -> Option<PathBuf> {
    let is_snap = std::env::var_os("SNAP").is_some();
    let snap_real_home = env_path("SNAP_REAL_HOME");
    let xdg_config_home = env_path("XDG_CONFIG_HOME");
    let home = env_path("HOME");
    resolve_config_dir(
        is_snap,
        snap_real_home.as_deref(),
        xdg_config_home.as_deref(),
        home.as_deref(),
    )
}

/// Path of the generated XDG autostart desktop entry, if the config directory
/// can be determined.
pub fn autostart_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("autostart").join(ENTRY_NAME))
}

/// Whether the autostart entry exists.
pub fn is_enabled() -> bool {
    autostart_path().is_some_and(|path| path.is_file())
}

fn quote_exec_arg(arg: &str) -> String {
    let escaped = arg.replace('%', "%%");
    let safe = !escaped.is_empty()
        && escaped
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/._-+:@".contains(&byte));
    if safe {
        return escaped;
    }

    let mut quoted = String::with_capacity(escaped.len() + 2);
    quoted.push('"');
    for ch in escaped.chars() {
        if matches!(ch, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    quoted.push('"');
    quoted
}

fn join_exec_args(args: &[String]) -> String {
    args.iter()
        .map(|arg| quote_exec_arg(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn autostart_exec() -> String {
    if crate::in_flatpak() {
        let app_id = std::env::var("FLATPAK_ID")
            .ok()
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| FLATPAK_APP_ID.to_string());
        let args = ["flatpak".to_string(), "run".to_string(), app_id];
        format!("{} --hidden", join_exec_args(&args))
    } else if let Some(snap_name) = std::env::var_os("SNAP_NAME").filter(|name| !name.is_empty()) {
        let args = [
            "snap".to_string(),
            "run".to_string(),
            snap_name.to_string_lossy().into_owned(),
        ];
        format!("{} --hidden", join_exec_args(&args))
    } else {
        let executable = std::env::current_exe()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "openrazer-tray".to_string());
        format!("{} --hidden", quote_exec_arg(&executable))
    }
}

fn desktop_entry(exec: &str, icon: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=OpenRazer Tray\n\
         Comment=Tray control panel for devices managed by the OpenRazer daemon\n\
         Exec={exec}\n\
         Icon={icon}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

fn apply_entry(path: &Path, content: &str, enabled: bool) -> io::Result<()> {
    if enabled {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, content)
    } else {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }
}

/// Create or remove the autostart entry.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let path = autostart_path().ok_or_else(|| {
        "cannot determine the autostart directory: HOME/XDG_CONFIG_HOME is not absolute".to_string()
    })?;
    let content = desktop_entry(&autostart_exec(), &autostart_icon());
    apply_entry(&path, &content, enabled).map_err(|err| {
        let hint = if std::env::var_os("SNAP").is_some() {
            " (on Snap installs, run `sudo snap connect openrazer-tray:autostart`)"
        } else if crate::in_flatpak() {
            " (Flatpak needs access to xdg-config/autostart)"
        } else {
            ""
        };
        format!("could not update {}: {err}{hint}", path.display())
    })
}

fn autostart_icon() -> String {
    if crate::in_flatpak() {
        FLATPAK_APP_ID.to_string()
    } else {
        "openrazer-tray".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn snap_uses_real_home_not_private_config_home() {
        let dir = resolve_config_dir(
            true,
            Some(Path::new("/home/user")),
            Some(Path::new("/home/user/snap/openrazer-tray/1/.config")),
            Some(Path::new("/home/user/snap/openrazer-tray/1")),
        );
        assert_eq!(dir, Some(PathBuf::from("/home/user/.config")));
    }

    #[test]
    fn xdg_config_home_precedes_home_and_relative_values_are_ignored() {
        let dir = resolve_config_dir(
            false,
            None,
            Some(Path::new("/tmp/config")),
            Some(Path::new("/home/user")),
        );
        assert_eq!(dir, Some(PathBuf::from("/tmp/config")));
        let dir = resolve_config_dir(
            false,
            None,
            Some(Path::new("relative")),
            Some(Path::new("/home/user")),
        );
        assert_eq!(dir, Some(PathBuf::from("/home/user/.config")));
    }

    #[test]
    fn exec_arguments_are_quoted_and_field_codes_escaped() {
        assert_eq!(
            quote_exec_arg("/usr/bin/openrazer-tray"),
            "/usr/bin/openrazer-tray"
        );
        assert_eq!(
            quote_exec_arg("/tmp/My App/openrazer-tray"),
            r#""/tmp/My App/openrazer-tray""#
        );
        assert_eq!(quote_exec_arg("/tmp/a$b"), r#""/tmp/a\$b""#);
        assert_eq!(quote_exec_arg("50%"), r#""50%%""#);
    }

    #[test]
    fn desktop_entry_starts_hidden_and_is_autostart_enabled() {
        let entry = desktop_entry("openrazer-tray --hidden", "openrazer-tray");
        assert!(entry.contains("Exec=openrazer-tray --hidden\n"));
        assert!(entry.contains("Icon=openrazer-tray\n"));
        assert!(entry.contains("Type=Application\n"));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true\n"));
    }

    #[test]
    fn applies_and_removes_the_entry() {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "openrazer-tray-autostart-{}-{id}",
            std::process::id()
        ));
        let path = dir.join("autostart").join(ENTRY_NAME);
        let content = desktop_entry("openrazer-tray --hidden", "openrazer-tray");

        apply_entry(&path, &content, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), content);

        apply_entry(&path, &content, false).unwrap();
        assert!(!path.exists());
        apply_entry(&path, &content, false).unwrap();

        let _ = fs::remove_dir_all(dir);
    }
}
