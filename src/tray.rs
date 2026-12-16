//! StatusNotifierItem tray: live battery/device icon, tooltip and quick menu.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use eframe::egui;
use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Icon, MenuItem, ToolTip};

use crate::icon;
use crate::model::{self, lock, Command, DeviceSnapshot, Shared, EQ_PRESETS};
use crate::notify::UiWaker;

const BRIGHTNESS_STEPS: [u8; 5] = [0, 25, 50, 75, 100];

pub struct TrayApp {
    shared: Shared,
    commands: Sender<Command>,
    open_requested: Arc<AtomicBool>,
    waker: UiWaker,
}

impl TrayApp {
    pub fn new(
        shared: Shared,
        commands: Sender<Command>,
        open_requested: Arc<AtomicBool>,
        waker: UiWaker,
    ) -> Self {
        Self {
            shared,
            commands,
            open_requested,
            waker,
        }
    }

    fn send(&self, command: Command) {
        lock(&self.shared).busy = true;
        let _ = self.commands.send(command);
        self.waker.wake();
    }

    fn request_open(&self) {
        self.open_requested.store(true, Ordering::SeqCst);

        // Best effort: also ask the compositor directly, in case the UI thread
        // is not currently producing frames (hidden window).
        if let Some(context) = self.waker.context() {
            context.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            context.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            context.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.waker.wake();
    }

    fn snapshot(&self) -> DeviceSnapshot {
        lock(&self.shared).snapshot.clone()
    }
}

fn device_name(snapshot: &DeviceSnapshot) -> String {
    snapshot
        .device_name
        .clone()
        .or_else(|| snapshot.device_type.clone())
        .unwrap_or_else(|| "OpenRazer device".to_string())
}

fn battery_text(snapshot: &DeviceSnapshot) -> String {
    match snapshot.battery_percent() {
        Some(percent) => format!("{percent}%"),
        None => "Battery unavailable".to_string(),
    }
}

fn charge_text(snapshot: &DeviceSnapshot) -> &'static str {
    if !snapshot.capabilities.charging {
        return "state unavailable";
    }
    match snapshot.charging {
        Some(true) => "charging",
        Some(false) => "discharging",
        None => "state unknown",
    }
}

fn toggle_text(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "On",
        Some(false) => "Off",
        None => "Unknown",
    }
}

fn tooltip_description(snapshot: &DeviceSnapshot) -> String {
    let caps = snapshot.capabilities;
    let mut lines = Vec::new();

    if caps.battery {
        lines.push(format!(
            "Battery: {} ({})",
            battery_text(snapshot),
            charge_text(snapshot)
        ));
    }
    if caps.sidetone {
        lines.push(format!(
            "Sidetone: {}",
            snapshot
                .sidetone
                .map(|level| format!("{level} / {}", model::SIDETONE_MAX))
                .unwrap_or_else(|| "unknown".to_string())
        ));
    }
    if caps.mic_noise_cancel {
        lines.push(format!(
            "Mic noise cancel: {}",
            toggle_text(snapshot.mic_noise_cancel)
        ));
    }
    if caps.power_saving {
        lines.push(format!(
            "Power saving: {}",
            toggle_text(snapshot.power_saving)
        ));
    }
    if caps.equalizer {
        lines.push(format!(
            "Equalizer: {}",
            snapshot
                .eq_preset
                .map(model::preset_name)
                .unwrap_or("unknown")
        ));
    }
    if caps.brightness {
        lines.push(format!(
            "Brightness: {}",
            snapshot
                .brightness
                .map(|value| format!("{:.0}%", value.round()))
                .unwrap_or_else(|| "unknown".to_string())
        ));
    }
    if caps.dpi {
        lines.push(format!(
            "DPI: {}",
            snapshot
                .dpi
                .map(|[x, y]| if x == y {
                    x.to_string()
                } else {
                    format!("{x} / {y}")
                })
                .unwrap_or_else(|| "unknown".to_string())
        ));
    }
    if caps.poll_rate {
        lines.push(format!(
            "Polling rate: {}",
            snapshot
                .poll_rate
                .map(|rate| format!("{rate} Hz"))
                .unwrap_or_else(|| "unknown".to_string())
        ));
    }
    if lines.is_empty() {
        lines.push("No supported controls".to_string());
    }
    lines.join("\n")
}

fn menu_details(snapshot: &DeviceSnapshot) -> Option<String> {
    let mut parts = Vec::new();
    if snapshot.capabilities.sidetone {
        parts.push(format!(
            "Sidetone {}",
            snapshot
                .sidetone
                .map(|level| level.to_string())
                .unwrap_or_else(|| "?".to_string())
        ));
    }
    if snapshot.capabilities.equalizer {
        parts.push(format!(
            "EQ {}",
            snapshot.eq_preset.map(model::preset_name).unwrap_or("?")
        ));
    }
    if snapshot.capabilities.brightness {
        parts.push(format!(
            "Brightness {}",
            snapshot
                .brightness
                .map(|value| format!("{:.0}%", value.round()))
                .unwrap_or_else(|| "?".to_string())
        ));
    }
    if snapshot.capabilities.dpi {
        parts.push(format!(
            "DPI {}",
            snapshot
                .dpi
                .map(|[x, y]| if x == y {
                    x.to_string()
                } else {
                    format!("{x}/{y}")
                })
                .unwrap_or_else(|| "?".to_string())
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

impl ksni::Tray for TrayApp {
    fn id(&self) -> String {
        "openrazer-tray".to_string()
    }

    fn title(&self) -> String {
        let snapshot = self.snapshot();
        let name = device_name(&snapshot);
        if snapshot.capabilities.battery {
            format!("{name} — {}", battery_text(&snapshot))
        } else {
            name
        }
    }

    fn icon_name(&self) -> String {
        // Deliberately empty: the icon is a procedurally drawn gauge, not a
        // theme icon. Returning a name here makes hosts (KDE in particular)
        // draw that theme icon instead of the pixmap, which used to turn the
        // tray into a generic headset/music-note glyph.
        String::new()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let snapshot = self.snapshot();
        icon::render(
            snapshot
                .capabilities
                .battery
                .then(|| snapshot.battery_percent())
                .flatten(),
            snapshot.charging.unwrap_or(false),
            &crate::theme::palette(),
        )
    }

    fn tool_tip(&self) -> ToolTip {
        let snapshot = self.snapshot();
        ToolTip {
            icon_name: String::new(),
            icon_pixmap: self.icon_pixmap(),
            title: device_name(&snapshot),
            description: tooltip_description(&snapshot),
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.request_open();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let snapshot = self.snapshot();
        let caps = snapshot.capabilities;
        let name = device_name(&snapshot);
        let mut items: Vec<MenuItem<Self>> = Vec::new();

        if caps.battery {
            items.push(
                StandardItem {
                    label: format!("{name} — {}", battery_text(&snapshot)),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
            items.push(
                StandardItem {
                    label: format!(
                        "Battery: {} ({})",
                        battery_text(&snapshot),
                        charge_text(&snapshot)
                    ),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
        } else {
            items.push(
                StandardItem {
                    label: name,
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
        }
        if let Some(details) = menu_details(&snapshot) {
            items.push(
                StandardItem {
                    label: details,
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
        }

        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Open Control Panel".to_string(),
                icon_name: "window-new".to_string(),
                activate: Box::new(|this: &mut Self| this.request_open()),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "Refresh".to_string(),
                icon_name: "view-refresh".to_string(),
                activate: Box::new(|this: &mut Self| this.send(Command::Refresh)),
                ..Default::default()
            }
            .into(),
        );

        let devices = lock(&self.shared).devices.clone();
        if devices.len() > 1 {
            let selected = devices
                .iter()
                .position(|entry| Some(&entry.path) == snapshot.device_path.as_ref())
                .unwrap_or(0);
            let paths: Vec<String> = devices.iter().map(|entry| entry.path.clone()).collect();
            let options = devices
                .iter()
                .map(|entry| RadioItem {
                    label: entry.label(),
                    ..Default::default()
                })
                .collect();
            let current = devices
                .get(selected)
                .map(|entry| entry.label())
                .unwrap_or_default();
            items.push(
                SubMenu {
                    label: format!("Device: {current}"),
                    submenu: vec![RadioGroup {
                        selected,
                        select: Box::new(move |this: &mut Self, index: usize| {
                            if let Some(path) = paths.get(index) {
                                this.send(Command::SelectDevice(path.clone()));
                            }
                        }),
                        options,
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
        }

        let mut preset_options = Vec::with_capacity(EQ_PRESETS.len());
        for (index, label) in EQ_PRESETS.iter().enumerate() {
            preset_options.push(RadioItem {
                label: format!("{index}. {label}"),
                ..Default::default()
            });
        }
        let mut sidetone_options = Vec::with_capacity(model::SIDETONE_MAX as usize + 1);
        for level in 0..=model::SIDETONE_MAX {
            sidetone_options.push(RadioItem {
                label: if level == 0 {
                    "0 (off)".to_string()
                } else {
                    level.to_string()
                },
                ..Default::default()
            });
        }

        let quick_actions = caps.equalizer
            || caps.sidetone
            || caps.mic_noise_cancel
            || caps.power_saving
            || caps.brightness
            || caps.lighting_off;
        if quick_actions {
            items.push(MenuItem::Separator);
        }

        if caps.equalizer {
            let preset = snapshot.eq_preset.unwrap_or(0);
            let preset_index = (preset as usize).min(EQ_PRESETS.len() - 1);
            items.push(
                SubMenu {
                    label: format!("Equalizer Preset: {}", model::preset_name(preset)),
                    submenu: vec![RadioGroup {
                        selected: preset_index,
                        select: Box::new(|this: &mut Self, index: usize| {
                            this.send(Command::SetEqPreset(index as u8));
                        }),
                        options: preset_options,
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
        }
        if caps.sidetone {
            let sidetone = snapshot.sidetone.unwrap_or(0).min(model::SIDETONE_MAX);
            items.push(
                SubMenu {
                    label: format!("Sidetone: {sidetone} / {}", model::SIDETONE_MAX),
                    submenu: vec![RadioGroup {
                        selected: sidetone as usize,
                        select: Box::new(|this: &mut Self, index: usize| {
                            this.send(Command::SetSidetone(index as u8));
                        }),
                        options: sidetone_options,
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
        }
        if caps.mic_noise_cancel {
            items.push(
                CheckmarkItem {
                    label: "Mic Noise Cancellation".to_string(),
                    checked: snapshot.mic_noise_cancel.unwrap_or(false),
                    activate: Box::new(|this: &mut Self| {
                        let next = !lock(&this.shared)
                            .snapshot
                            .mic_noise_cancel
                            .unwrap_or(false);
                        this.send(Command::SetMicNoiseCancel(next));
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        if caps.power_saving {
            items.push(
                CheckmarkItem {
                    label: "Power Saving".to_string(),
                    checked: snapshot.power_saving.unwrap_or(false),
                    activate: Box::new(|this: &mut Self| {
                        let next = !lock(&this.shared).snapshot.power_saving.unwrap_or(false);
                        this.send(Command::SetPowerSaving(next));
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        if caps.brightness {
            let current = snapshot
                .brightness
                .map(|value| value.round().clamp(0.0, 100.0) as u8)
                .unwrap_or(0);
            let mut steps = BRIGHTNESS_STEPS.to_vec();
            if !steps.contains(&current) {
                steps.push(current);
                steps.sort_unstable();
            }
            let selected = steps.iter().position(|step| *step == current).unwrap_or(0);
            let brightness_options = steps
                .iter()
                .map(|step| RadioItem {
                    label: format!("{step}%"),
                    ..Default::default()
                })
                .collect();
            items.push(
                SubMenu {
                    label: format!("Brightness: {current}%"),
                    submenu: vec![RadioGroup {
                        selected,
                        select: Box::new(move |this: &mut Self, index: usize| {
                            if let Some(step) = steps.get(index) {
                                this.send(Command::SetBrightness(*step));
                            }
                        }),
                        options: brightness_options,
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
        }
        if caps.lighting_off {
            items.push(
                StandardItem {
                    label: "Lighting Off".to_string(),
                    activate: Box::new(|this: &mut Self| {
                        this.send(Command::SetLighting(model::LightingEffect::Off));
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }

        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Quit".to_string(),
                icon_name: "application-exit".to_string(),
                activate: Box::new(|_this: &mut Self| std::process::exit(0)),
                ..Default::default()
            }
            .into(),
        );

        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capabilities::Capabilities;

    fn snapshot() -> DeviceSnapshot {
        DeviceSnapshot {
            device_name: Some("Razer Test".to_string()),
            battery: Some(42.0),
            charging: Some(true),
            sidetone: Some(5),
            eq_preset: Some(2),
            brightness: Some(75.0),
            dpi: Some([1_600, 1_600]),
            capabilities: Capabilities {
                battery: true,
                charging: true,
                sidetone: true,
                equalizer: true,
                brightness: true,
                dpi: true,
                ..Capabilities::default()
            },
            ..DeviceSnapshot::default()
        }
    }

    #[test]
    fn tooltip_only_mentions_supported_features() {
        let text = tooltip_description(&snapshot());
        assert!(text.contains("Battery: 42% (charging)"));
        assert!(text.contains("Sidetone: 5 / 15"));
        assert!(text.contains("Equalizer: Music"));
        assert!(text.contains("Brightness: 75%"));
        assert!(text.contains("DPI: 1600"));
        assert!(!text.contains("Polling rate"));
        assert!(!text.contains("Power saving"));
    }

    #[test]
    fn tooltip_for_device_without_battery_says_nothing_about_battery() {
        let snapshot = DeviceSnapshot {
            device_name: Some("Razer Mouse".to_string()),
            dpi: Some([800, 1_600]),
            capabilities: Capabilities {
                dpi: true,
                ..Capabilities::default()
            },
            ..DeviceSnapshot::default()
        };
        let text = tooltip_description(&snapshot);
        assert_eq!(text, "DPI: 800 / 1600");
    }

    #[test]
    fn tooltip_for_unsupported_device_is_explicit() {
        assert_eq!(
            tooltip_description(&DeviceSnapshot::default()),
            "No supported controls"
        );
    }

    #[test]
    fn menu_details_join_only_present_values() {
        let details = menu_details(&snapshot()).unwrap();
        assert!(details.contains("Sidetone 5"));
        assert!(details.contains("EQ Music"));
        assert!(details.contains("Brightness 75%"));
        assert!(details.contains("DPI 1600"));
        assert!(menu_details(&DeviceSnapshot::default()).is_none());
    }

    #[test]
    fn device_name_falls_back_to_type_then_generic_label() {
        let mut snapshot = DeviceSnapshot::default();
        assert_eq!(device_name(&snapshot), "OpenRazer device");
        snapshot.device_type = Some("mouse".to_string());
        assert_eq!(device_name(&snapshot), "mouse");
        snapshot.device_name = Some("Razer Mouse".to_string());
        assert_eq!(device_name(&snapshot), "Razer Mouse");
    }
}
