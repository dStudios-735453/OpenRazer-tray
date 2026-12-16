//! Shared data model: device snapshot, commands and value validation.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::capabilities::Capabilities;

pub const EQ_BAND_COUNT: usize = 10;
pub const EQ_MIN: i8 = -6;
pub const EQ_MAX: i8 = 6;
pub const SIDETONE_MAX: u8 = 15;

/// Presets exposed by `razer.device.audio.headset.setEqualizerPreset`.
pub const EQ_PRESETS: [&str; 4] = ["Default", "Game", "Music", "Movie"];

/// Nominal centre frequencies of the ten equalizer bands, in Hz.
pub const EQ_FREQUENCIES: [u32; EQ_BAND_COUNT] =
    [31, 62, 125, 250, 500, 1_000, 2_000, 4_000, 8_000, 16_000];

/// Polling rates most OpenRazer mice accept, in Hz.
pub const POLL_RATES: [u16; 4] = [125, 250, 500, 1_000];

pub type EqBands = [i8; EQ_BAND_COUNT];

/// One device as advertised by the daemon.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceEntry {
    pub path: String,
    pub serial: String,
    pub name: String,
    pub device_type: String,
    pub capabilities: Capabilities,
}

impl DeviceEntry {
    /// Short label for the device picker.
    pub fn label(&self) -> String {
        let name = if self.name.is_empty() {
            self.serial.clone()
        } else {
            self.name.clone()
        };
        if self.device_type.is_empty() {
            name
        } else {
            format!("{name} ({})", self.device_type)
        }
    }
}

/// Format a band set the way OpenRazer expects it on D-Bus.
pub fn format_eq_bands(bands: &EqBands) -> String {
    bands
        .iter()
        .map(|band| band.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse and validate the string returned by `getEqualizerBands`.
///
/// The daemon normally returns ten space separated integers in `-6..=6`, but
/// be tolerant of commas, tabs and extra whitespace.
pub fn parse_eq_bands(raw: &str) -> Result<EqBands, String> {
    let mut bands = [0i8; EQ_BAND_COUNT];
    let mut count = 0usize;

    for token in raw.split(|c: char| c.is_whitespace() || c == ',') {
        if token.is_empty() {
            continue;
        }
        if count == EQ_BAND_COUNT {
            return Err(format!(
                "expected {EQ_BAND_COUNT} equalizer bands, got more"
            ));
        }
        let value: i32 = token
            .parse()
            .map_err(|_| format!("invalid equalizer band value {token:?}"))?;
        if !(EQ_MIN as i32..=EQ_MAX as i32).contains(&value) {
            return Err(format!(
                "equalizer band {value} outside supported range {EQ_MIN}..={EQ_MAX}"
            ));
        }
        bands[count] = value as i8;
        count += 1;
    }

    if count != EQ_BAND_COUNT {
        return Err(format!(
            "expected {EQ_BAND_COUNT} equalizer bands, got {count}"
        ));
    }

    Ok(bands)
}

pub fn preset_name(preset: u8) -> &'static str {
    EQ_PRESETS.get(preset as usize).copied().unwrap_or("Custom")
}

/// A lighting effect the panel can apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightingEffect {
    Off,
    Spectrum,
    Wave,
    Static([u8; 3]),
    Breathing([u8; 3]),
}

/// One reading of a device. Any field may be missing when the device is asleep,
/// unplugged, unsupported or the daemon rejected the call.
#[derive(Debug, Clone, Default)]
pub struct DeviceSnapshot {
    pub battery: Option<f64>,
    pub charging: Option<bool>,
    pub idle_time: Option<u64>,
    pub eq_preset: Option<u8>,
    pub eq_bands: Option<EqBands>,
    pub sidetone: Option<u8>,
    pub mic_noise_cancel: Option<bool>,
    pub power_saving: Option<bool>,
    pub brightness: Option<f64>,
    pub dpi: Option<[u16; 2]>,
    pub max_dpi: Option<u16>,
    pub poll_rate: Option<u16>,
    pub device_name: Option<String>,
    pub device_type: Option<String>,
    pub device_path: Option<String>,
    pub serial: Option<String>,
    pub firmware: Option<String>,
    pub device_mode: Option<String>,
    /// Features the daemon advertises for this device.
    pub capabilities: Capabilities,
    /// Whether the last poll reached the device at all. Stale values may still
    /// be present when this is false.
    pub reachable: bool,
    /// Last error reported by the worker, cleared on a fully successful poll.
    pub error: Option<String>,
    pub last_update: Option<Instant>,
}

impl DeviceSnapshot {
    /// Battery percentage clamped for display, if one was read.
    pub fn battery_percent(&self) -> Option<u8> {
        self.battery
            .filter(|value| *value >= 0.0)
            .map(|value| value.round().clamp(0.0, 100.0) as u8)
    }

    /// Whether the poll returned at least one feature value. Device identity
    /// alone does not count: the daemon can always answer those.
    pub fn has_data(&self) -> bool {
        self.battery.is_some()
            || self.charging.is_some()
            || self.idle_time.is_some()
            || self.eq_preset.is_some()
            || self.eq_bands.is_some()
            || self.sidetone.is_some()
            || self.mic_noise_cancel.is_some()
            || self.power_saving.is_some()
            || self.brightness.is_some()
            || self.dpi.is_some()
            || self.poll_rate.is_some()
            || self.device_mode.is_some()
    }
}

/// Keep the last good reading when a poll cannot reach the device at all.
///
/// A partially successful poll is used as-is. A completely failed one only
/// updates the error, identity and capabilities, and leaves the previous values
/// and timestamp so the window can show how stale they are.
pub fn merge_snapshot(previous: &DeviceSnapshot, fresh: DeviceSnapshot) -> DeviceSnapshot {
    if fresh.has_data() {
        return fresh;
    }

    let mut kept = previous.clone();
    kept.device_path = fresh.device_path.or(kept.device_path);
    kept.device_name = fresh.device_name.or(kept.device_name);
    kept.device_type = fresh.device_type.or(kept.device_type);
    kept.serial = fresh.serial.or(kept.serial);
    kept.firmware = fresh.firmware.or(kept.firmware);
    kept.capabilities = fresh.capabilities;
    kept.error = fresh.error;
    kept.reachable = false;
    kept
}

/// Messages sent from the UI or tray to the worker thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Refresh,
    SelectDevice(String),
    SetIdleTime(u64),
    SetEqPreset(u8),
    SetEqBands(EqBands),
    SetSidetone(u8),
    SetMicNoiseCancel(bool),
    SetPowerSaving(bool),
    SetBrightness(u8),
    SetDpi(u16, u16),
    SetPollRate(u16),
    SetLighting(LightingEffect),
}

#[derive(Debug, Clone, Default)]
pub struct SharedState {
    pub snapshot: DeviceSnapshot,
    /// Every device the daemon currently reports.
    pub devices: Vec<DeviceEntry>,
    /// Incremented whenever the snapshot is replaced, so views can sync local edits.
    pub revision: u64,
    /// True while a command is being applied or a poll is running.
    pub busy: bool,
}

impl SharedState {
    pub fn new() -> Self {
        Self::default()
    }
}

pub type Shared = Arc<Mutex<SharedState>>;

pub fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, SharedState> {
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_band_string() {
        let bands = parse_eq_bands("0 0 0 0 0 0 0 0 0 0").unwrap();
        assert_eq!(bands, [0; EQ_BAND_COUNT]);
    }

    #[test]
    fn parses_extreme_bands() {
        let bands = parse_eq_bands("-6 6 -6 6 -6 6 -6 6 -6 6").unwrap();
        assert_eq!(bands, [-6, 6, -6, 6, -6, 6, -6, 6, -6, 6]);
    }

    #[test]
    fn tolerates_commas_and_extra_whitespace() {
        let bands = parse_eq_bands("  1, 2 ,3\t4\n5 6 -1 -2 -3 0 ").unwrap();
        assert_eq!(bands, [1, 2, 3, 4, 5, 6, -1, -2, -3, 0]);
    }

    #[test]
    fn rejects_out_of_range_band() {
        assert!(parse_eq_bands("0 0 0 0 0 0 0 0 0 7").is_err());
        assert!(parse_eq_bands("-7 0 0 0 0 0 0 0 0 0").is_err());
    }

    #[test]
    fn rejects_wrong_count_and_garbage() {
        assert!(parse_eq_bands("0 0 0").is_err());
        assert!(parse_eq_bands("").is_err());
        assert!(parse_eq_bands("0 0 0 0 0 0 0 0 0 0 0").is_err());
        assert!(parse_eq_bands("0 0 0 0 0 0 0 0 0 x").is_err());
    }

    #[test]
    fn formats_bands_for_the_daemon() {
        assert_eq!(
            format_eq_bands(&[-6, -3, 0, 1, 2, 3, 4, 5, 6, -1]),
            "-6 -3 0 1 2 3 4 5 6 -1"
        );
    }

    #[test]
    fn battery_handles_unknown_sentinel() {
        let mut snapshot = DeviceSnapshot {
            battery: Some(-1.0),
            ..DeviceSnapshot::default()
        };
        assert_eq!(snapshot.battery_percent(), None);
        snapshot.battery = Some(40.4);
        assert_eq!(snapshot.battery_percent(), Some(40));
    }

    #[test]
    fn keeps_the_last_reading_when_the_device_disappears() {
        let when = Instant::now();
        let previous = DeviceSnapshot {
            battery: Some(40.0),
            charging: Some(false),
            device_path: Some(format!("{}/old", crate::dbus::DEVICE_ROOT)),
            last_update: Some(when),
            ..DeviceSnapshot::default()
        };

        let fresh = DeviceSnapshot {
            device_path: Some(format!("{}/new", crate::dbus::DEVICE_ROOT)),
            error: Some("getBattery(no reply)".to_string()),
            ..DeviceSnapshot::default()
        };
        let merged = merge_snapshot(&previous, fresh);

        assert_eq!(merged.battery, Some(40.0));
        assert_eq!(merged.charging, Some(false));
        assert_eq!(merged.last_update, Some(when));
        assert!(!merged.reachable);
        let expected_path = format!("{}/new", crate::dbus::DEVICE_ROOT);
        assert_eq!(merged.device_path.as_deref(), Some(expected_path.as_str()));
        assert_eq!(merged.error.as_deref(), Some("getBattery(no reply)"));
    }

    #[test]
    fn uses_a_successful_reading_even_if_the_previous_one_had_more_fields() {
        let previous = DeviceSnapshot {
            battery: Some(80.0),
            sidetone: Some(8),
            ..DeviceSnapshot::default()
        };
        let fresh = DeviceSnapshot {
            battery: Some(79.0),
            ..DeviceSnapshot::default()
        };
        let merged = merge_snapshot(&previous, fresh);
        assert_eq!(merged.battery, Some(79.0));
        assert_eq!(merged.sidetone, None);
    }

    #[test]
    fn device_identity_alone_is_not_data() {
        let snapshot = DeviceSnapshot {
            device_name: Some("Razer Mouse".to_string()),
            device_type: Some("mouse".to_string()),
            ..DeviceSnapshot::default()
        };
        assert!(!snapshot.has_data());
    }

    #[test]
    fn any_feature_counts_as_data() {
        for snapshot in [
            DeviceSnapshot {
                brightness: Some(50.0),
                ..Default::default()
            },
            DeviceSnapshot {
                dpi: Some([800, 800]),
                ..Default::default()
            },
            DeviceSnapshot {
                poll_rate: Some(1_000),
                ..Default::default()
            },
        ] {
            assert!(snapshot.has_data());
        }
    }

    #[test]
    fn labels_devices_with_name_and_type() {
        let entry = DeviceEntry {
            path: "/org/razer/device/X".to_string(),
            serial: "X".to_string(),
            name: "Razer Mouse".to_string(),
            device_type: "mouse".to_string(),
            capabilities: Capabilities::default(),
        };
        assert_eq!(entry.label(), "Razer Mouse (mouse)");

        let bare = DeviceEntry {
            name: String::new(),
            device_type: String::new(),
            ..entry
        };
        assert_eq!(bare.label(), "X");
    }
}
