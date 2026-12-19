//! Thin blocking client for the OpenRazer session D-Bus API.
//!
//! Nothing here is specific to one model: devices are discovered from the
//! daemon, their interfaces are read from the introspection document, and only
//! the methods a device advertises are called.

use std::cell::Cell;
use std::time::{Duration, Instant};

use dbus::blocking::{Connection, Proxy};

use crate::capabilities::{
    Capabilities, BRIGHTNESS_IFACE, CHROMA_IFACE, DPI_IFACE, HEADSET_IFACE, MISC_IFACE, POWER_IFACE,
};
use crate::model::{self, DeviceEntry, DeviceSnapshot, EqBands, LightingEffect};

pub const RAZER_DEST: &str = "org.razer";
pub const DEVICE_ROOT: &str = "/org/razer/device";

const DAEMON_ROOT: &str = "/org/razer";
const DEVICES_IFACE: &str = "razer.devices";
const INTROSPECTABLE_IFACE: &str = "org.freedesktop.DBus.Introspectable";

const CALL_TIMEOUT: Duration = Duration::from_secs(5);

pub struct RazerClient {
    conn: Connection,
    path: String,
    entry: DeviceEntry,
    devices: Vec<DeviceEntry>,
    capabilities: Cell<Capabilities>,
}

impl RazerClient {
    /// Connect to the user session bus and resolve the device object path.
    ///
    /// `path` wins when given; otherwise the daemon's device list and the
    /// children of `/org/razer/device` are probed and the first device that
    /// actually reports a battery is used, falling back to the first device.
    pub fn connect(path: Option<&str>) -> Result<Self, String> {
        let conn = Connection::new_session()
            .map_err(|err| format!("cannot connect to the session bus: {err}"))?;

        let mut devices = list_devices(&conn);

        let path = match path.map(str::trim).filter(|path| !path.is_empty()) {
            Some(path) => path.to_string(),
            None => pick_device(&devices, |path| read_battery(&conn, path)).ok_or_else(|| {
                "no OpenRazer devices found; is openrazer-daemon running?".to_string()
            })?,
        };

        let entry = match devices.iter().find(|entry| entry.path == path) {
            Some(entry) => entry.clone(),
            None => introspect_device(&conn, &path)
                .map_err(|err| format!("cannot read {path}: {err}"))?,
        };
        if !devices.iter().any(|existing| existing.path == path) {
            devices.push(entry.clone());
        }

        let capabilities = Cell::new(entry.capabilities);
        Ok(Self {
            conn,
            path,
            entry,
            devices,
            capabilities,
        })
    }

    pub fn devices(&self) -> &[DeviceEntry] {
        &self.devices
    }

    /// Re-read the daemon's device list on the existing connection.
    ///
    /// OpenRazer can add or remove object paths at runtime (a headset moving
    /// between its wired and wireless nodes, for example), so the list from
    /// the initial connect must not be treated as permanent.
    pub fn refresh_devices(&mut self) -> Vec<DeviceEntry> {
        self.devices = list_devices(&self.conn);
        self.devices.clone()
    }

    /// Re-run auto discovery against the current device list.
    ///
    /// Keeps an explicitly chosen path untouched; only called when the worker
    /// is in auto-selection mode. Returns whether the active device changed.
    pub fn follow_auto_device(&mut self) -> bool {
        let Some(path) = pick_device(&self.devices, |path| read_battery(&self.conn, path)) else {
            return false;
        };
        if path == self.path {
            return false;
        }
        let Some(entry) = self
            .devices
            .iter()
            .find(|entry| entry.path == path)
            .cloned()
        else {
            return false;
        };
        self.path = entry.path.clone();
        self.capabilities.set(entry.capabilities);
        self.entry = entry;
        true
    }

    pub fn capabilities(&self) -> Capabilities {
        self.capabilities.get()
    }

    /// Read every supported value. Individual failures do not abort the poll;
    /// they are collected in the returned snapshot's `error` field.
    pub fn read_snapshot(&self) -> DeviceSnapshot {
        let proxy = self
            .conn
            .with_proxy(RAZER_DEST, self.path.as_str(), CALL_TIMEOUT);
        let mut caps = self.capabilities.get();

        let mut snapshot = DeviceSnapshot {
            device_path: Some(self.path.clone()),
            device_name: non_empty(&self.entry.name),
            device_type: non_empty(&self.entry.device_type),
            serial: non_empty(&self.entry.serial),
            capabilities: caps,
            last_update: Some(Instant::now()),
            ..DeviceSnapshot::default()
        };
        let mut errors: Vec<String> = Vec::new();

        if let Ok((firmware,)) =
            proxy.method_call::<(String,), (), _, _>(MISC_IFACE, "getFirmware", ())
        {
            snapshot.firmware = non_empty(&firmware);
        }
        if let Ok((serial,)) = proxy.method_call::<(String,), (), _, _>(MISC_IFACE, "getSerial", ())
        {
            snapshot.serial = non_empty(&serial);
        }

        macro_rules! read {
            ($field:ident, $iface:expr, $method:literal, $ty:ty, $convert:expr) => {
                match proxy.method_call::<($ty,), (), _, _>($iface, $method, ()) {
                    Ok((value,)) => snapshot.$field = Some(($convert)(value)),
                    Err(err) => errors.push(format!("{}({err})", $method)),
                }
            };
        }

        if caps.battery {
            read!(battery, POWER_IFACE, "getBattery", f64, |value| value);
        }
        if caps.charging {
            read!(charging, POWER_IFACE, "isCharging", bool, |value| value);
        }
        if caps.idle_time {
            read!(idle_time, POWER_IFACE, "getIdleTime", u16, u64::from);
        }
        if caps.equalizer {
            read!(
                eq_preset,
                HEADSET_IFACE,
                "getEqualizerPreset",
                u8,
                |value| value
            );
        }
        if caps.sidetone {
            read!(sidetone, HEADSET_IFACE, "getSidetone", u8, |value| value);
        }
        if caps.mic_noise_cancel {
            read!(
                mic_noise_cancel,
                HEADSET_IFACE,
                "getMicNoiseCancel",
                u8,
                |value| value != 0
            );
        }
        if caps.power_saving {
            read!(
                power_saving,
                HEADSET_IFACE,
                "getPowerSaving",
                u8,
                |value| value != 0
            );
        }
        if caps.brightness {
            read!(
                brightness,
                BRIGHTNESS_IFACE,
                "getBrightness",
                f64,
                |value| value
            );
        }
        if caps.poll_rate {
            read!(poll_rate, MISC_IFACE, "getPollRate", i32, |value| {
                u16::try_from(value).unwrap_or(0)
            });
        }

        if caps.device_mode {
            match proxy.method_call::<(String,), (), _, _>(MISC_IFACE, "getDeviceMode", ()) {
                Ok((mode,)) => snapshot.device_mode = non_empty(&mode),
                Err(_) => {
                    // The daemon registers these methods on every device even
                    // when the driver has no `device_mode` attribute; do not
                    // keep trying (or complaining) on every poll.
                    caps.device_mode = false;
                }
            }
        }

        if caps.equalizer_bands {
            match proxy.method_call::<(String,), (), _, _>(HEADSET_IFACE, "getEqualizerBands", ()) {
                Ok((raw,)) => match model::parse_eq_bands(&raw) {
                    Ok(bands) => snapshot.eq_bands = Some(bands),
                    Err(err) => errors.push(format!("getEqualizerBands({err})")),
                },
                Err(err) => errors.push(format!("getEqualizerBands({err})")),
            }
        }

        if caps.dpi {
            match proxy.method_call::<(Vec<i32>,), (), _, _>(DPI_IFACE, "getDPI", ()) {
                Ok((values,)) => snapshot.dpi = dpi_pair(&values),
                Err(err) => errors.push(format!("getDPI({err})")),
            }
            if let Ok((max,)) = proxy.method_call::<(i32,), (), _, _>(DPI_IFACE, "maxDPI", ()) {
                snapshot.max_dpi = u16::try_from(max).ok();
            }
        }

        // `getBattery` reports -1.0 when it has no reading.
        snapshot.battery = snapshot.battery.filter(|value| *value >= 0.0);
        // A rejected poll rate is reported as 0.
        snapshot.poll_rate = snapshot.poll_rate.filter(|rate| *rate > 0);

        snapshot.capabilities = caps;
        self.capabilities.set(caps);

        snapshot.error = if errors.is_empty() {
            None
        } else {
            Some(errors.join("; "))
        };
        snapshot.reachable = snapshot.has_data();

        snapshot
    }

    fn require(&self, supported: bool, feature: &str) -> Result<(), String> {
        if supported {
            Ok(())
        } else {
            Err(format!("{feature} is not supported by this device"))
        }
    }

    pub fn set_idle_time(&self, seconds: u64) -> Result<(), String> {
        self.require(self.capabilities().idle_time, "idle timer")?;
        // 0xFFFF is rejected by the driver.
        let seconds = seconds.min(u16::MAX as u64 - 1) as u16;
        self.call(POWER_IFACE, "setIdleTime", (seconds,))
    }

    pub fn set_eq_preset(&self, preset: u8) -> Result<(), String> {
        self.require(self.capabilities().equalizer, "equalizer preset")?;
        if preset as usize >= model::EQ_PRESETS.len() {
            return Err(format!("unknown equalizer preset {preset}"));
        }
        self.call(HEADSET_IFACE, "setEqualizerPreset", (preset,))
    }

    pub fn set_eq_bands(&self, bands: &EqBands) -> Result<(), String> {
        self.require(self.capabilities().equalizer_bands, "equalizer bands")?;
        for band in bands {
            if !(model::EQ_MIN..=model::EQ_MAX).contains(band) {
                return Err(format!(
                    "equalizer band {band} outside supported range {}..={}",
                    model::EQ_MIN,
                    model::EQ_MAX
                ));
            }
        }
        let payload = model::format_eq_bands(bands);
        self.call(HEADSET_IFACE, "setEqualizerBands", (payload,))
    }

    pub fn set_sidetone(&self, level: u8) -> Result<(), String> {
        self.require(self.capabilities().sidetone, "sidetone")?;
        let level = level.min(model::SIDETONE_MAX);
        self.call(HEADSET_IFACE, "setSidetone", (level,))
    }

    pub fn set_mic_noise_cancel(&self, enabled: bool) -> Result<(), String> {
        self.require(
            self.capabilities().mic_noise_cancel,
            "microphone noise cancellation",
        )?;
        self.call(HEADSET_IFACE, "setMicNoiseCancel", (u8::from(enabled),))
    }

    pub fn set_power_saving(&self, enabled: bool) -> Result<(), String> {
        self.require(self.capabilities().power_saving, "power saving")?;
        self.call(HEADSET_IFACE, "setPowerSaving", (u8::from(enabled),))
    }

    pub fn set_brightness(&self, percent: u8) -> Result<(), String> {
        self.require(self.capabilities().brightness, "brightness")?;
        let percent = percent.min(100);
        self.call(BRIGHTNESS_IFACE, "setBrightness", (f64::from(percent),))
    }

    pub fn set_dpi(&self, x: u16, y: u16) -> Result<(), String> {
        self.require(self.capabilities().dpi, "DPI")?;
        if x == 0 || y == 0 {
            return Err("DPI values must be greater than zero".to_string());
        }
        self.call(DPI_IFACE, "setDPI", (x, y))
    }

    pub fn set_poll_rate(&self, hz: u16) -> Result<(), String> {
        self.require(self.capabilities().poll_rate, "polling rate")?;
        if hz == 0 {
            return Err("polling rate must be greater than zero".to_string());
        }
        self.call(MISC_IFACE, "setPollRate", (hz,))
    }

    pub fn set_lighting(&self, effect: LightingEffect) -> Result<(), String> {
        let caps = self.capabilities();
        match effect {
            LightingEffect::Off => {
                self.require(caps.lighting_off, "lighting off")?;
                self.call(CHROMA_IFACE, "setNone", ())
            }
            LightingEffect::Spectrum => {
                self.require(caps.spectrum, "spectrum lighting")?;
                self.call(CHROMA_IFACE, "setSpectrum", ())
            }
            // Direction 1 is the usual "wave to the right".
            LightingEffect::Wave => {
                self.require(caps.wave, "wave lighting")?;
                self.call(CHROMA_IFACE, "setWave", (1i32,))
            }
            LightingEffect::Static([r, g, b]) => {
                self.require(caps.static_lighting, "static lighting")?;
                self.call(CHROMA_IFACE, "setStatic", (r, g, b))
            }
            LightingEffect::Breathing([r, g, b]) => {
                self.require(caps.breathing, "breathing lighting")?;
                self.call(CHROMA_IFACE, "setBreathSingle", (r, g, b))
            }
        }
    }

    fn call<A: dbus::arg::AppendAll>(
        &self,
        interface: &str,
        method: &str,
        args: A,
    ) -> Result<(), String> {
        let proxy = self
            .conn
            .with_proxy(RAZER_DEST, self.path.as_str(), CALL_TIMEOUT);
        proxy
            .method_call::<(), _, _, _>(interface, method, args)
            .map_err(|err| format!("{method} failed: {err}"))
    }
}

/// Every device the daemon currently knows about.
pub fn list_devices(conn: &Connection) -> Vec<DeviceEntry> {
    candidate_paths(conn)
        .into_iter()
        .filter_map(|path| introspect_device(conn, &path).ok())
        .collect()
}

/// Candidate object paths, from the daemon's list and from the object tree.
fn candidate_paths(conn: &Connection) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();

    // `razer.devices.getDevices` is the authoritative list of serials; the
    // object-manager API is not implemented by OpenRazer.
    if let Ok(serials) = device_serials(conn) {
        for serial in serials {
            push_candidate(&mut candidates, format!("{DEVICE_ROOT}/{serial}"));
        }
    }

    // Fallback for daemons that do not answer `getDevices`.
    if let Ok(nodes) = introspect_children(conn, DEVICE_ROOT) {
        for name in nodes {
            push_candidate(&mut candidates, format!("{DEVICE_ROOT}/{name}"));
        }
    }

    candidates
}

fn introspect_device(conn: &Connection, path: &str) -> Result<DeviceEntry, String> {
    let xml = introspect(conn, path).map_err(|err| err.to_string())?;
    let capabilities = Capabilities::parse(&xml);
    let proxy = Proxy::new(RAZER_DEST, path, CALL_TIMEOUT, conn);

    let read = |method: &str| -> Option<String> {
        proxy
            .method_call::<(String,), (), _, _>(MISC_IFACE, method, ())
            .ok()
            .map(|(value,)| value)
    };

    let serial = read("getSerial")
        .or_else(|| path.rsplit('/').next().map(str::to_string))
        .unwrap_or_default();

    Ok(DeviceEntry {
        path: path.to_string(),
        serial,
        name: read("getDeviceName").unwrap_or_default(),
        device_type: read("getDeviceType").unwrap_or_default(),
        capabilities,
    })
}

fn non_empty(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_string())
}

/// Turn the array returned by `getDPI` into an `(x, y)` pair.
fn dpi_pair(values: &[i32]) -> Option<[u16; 2]> {
    let first = u16::try_from(*values.first()?).ok()?;
    let second = values
        .get(1)
        .and_then(|value| u16::try_from(*value).ok())
        .unwrap_or(first);
    Some([first, second])
}

fn push_candidate(candidates: &mut Vec<String>, path: String) {
    if !candidates.iter().any(|existing| existing == &path) {
        candidates.push(path);
    }
}

/// Choose the most useful of several devices.
///
/// The first device that reports a real battery reading wins; otherwise the
/// first device that advertises a battery is kept, and finally any device at
/// all, so a wired mouse still shows its controls.
fn pick_device<F>(devices: &[DeviceEntry], mut battery: F) -> Option<String>
where
    F: FnMut(&str) -> Option<f64>,
{
    let mut fallback = None;
    for entry in devices {
        if !entry.capabilities.battery {
            continue;
        }
        if fallback.is_none() {
            fallback = Some(entry.path.clone());
        }
        if battery(&entry.path).is_some_and(|value| value >= 0.0) {
            return Some(entry.path.clone());
        }
    }
    fallback.or_else(|| devices.first().map(|entry| entry.path.clone()))
}

fn read_battery(conn: &Connection, path: &str) -> Option<f64> {
    let proxy = Proxy::new(RAZER_DEST, path, CALL_TIMEOUT, conn);
    let (battery,): (f64,) = proxy.method_call(POWER_IFACE, "getBattery", ()).ok()?;
    (battery >= 0.0).then_some(battery)
}

fn device_serials(conn: &Connection) -> Result<Vec<String>, dbus::Error> {
    let proxy = Proxy::new(RAZER_DEST, DAEMON_ROOT, CALL_TIMEOUT, conn);
    let (serials,): (Vec<String>,) = proxy.method_call(DEVICES_IFACE, "getDevices", ())?;
    Ok(serials)
}

fn introspect(conn: &Connection, path: &str) -> Result<String, dbus::Error> {
    let proxy = Proxy::new(RAZER_DEST, path, CALL_TIMEOUT, conn);
    let (xml,): (String,) = proxy.method_call(INTROSPECTABLE_IFACE, "Introspect", ())?;
    Ok(xml)
}

fn introspect_children(conn: &Connection, path: &str) -> Result<Vec<String>, dbus::Error> {
    let xml = introspect(conn, path)?;
    Ok(child_node_names(&xml))
}

/// Extract the `<node name="..."/>` children from an introspection document.
///
/// Names may be relative (`MR123`) or absolute (`/org/razer/device/MR123`);
/// absolute names are reduced to their final path element.
pub fn child_node_names(xml: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut rest = xml;
    let mut first = true;

    while let Some(start) = rest.find("<node") {
        rest = &rest[start + "<node".len()..];
        if first {
            // The document element is the node being introspected, not a child.
            first = false;
            continue;
        }
        let Some(name_at) = rest.find("name=\"") else {
            continue;
        };
        let after = &rest[name_at + "name=\"".len()..];
        let Some(end) = after.find('"') else {
            continue;
        };
        let name = after[..end].trim();
        let name = name.rsplit('/').next().unwrap_or(name).trim();
        if !name.is_empty() && !names.iter().any(|existing| existing == name) {
            names.push(name.to_string());
        }
    }

    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, battery: bool) -> DeviceEntry {
        DeviceEntry {
            path: path.to_string(),
            serial: path.rsplit('/').next().unwrap_or(path).to_string(),
            name: String::new(),
            device_type: String::new(),
            capabilities: Capabilities {
                battery,
                ..Capabilities::default()
            },
        }
    }

    #[test]
    fn reads_relative_child_nodes() {
        let xml = r#"<node>
            <node name="MR2639D39107568057D"/>
            <node name="Other"/>
        </node>"#;
        assert_eq!(
            child_node_names(xml),
            vec!["MR2639D39107568057D".to_string(), "Other".to_string()]
        );
    }

    #[test]
    fn reduces_absolute_child_names() {
        let xml = r#"<node name="/org/razer/device">
            <node name="/org/razer/device/MR1"/>
        </node>"#;
        assert_eq!(child_node_names(xml), vec!["MR1".to_string()]);
    }

    #[test]
    fn handles_empty_or_malformed_documents() {
        assert!(child_node_names("").is_empty());
        assert!(child_node_names("<node></node>").is_empty());
        assert!(child_node_names("<node name=\"x\">").is_empty());
    }

    #[test]
    fn prefers_the_device_that_reports_a_battery() {
        // The receiver is listed first but is asleep; the wired device answers.
        let devices = vec![
            entry("/org/razer/device/dongle", true),
            entry("/org/razer/device/usb", true),
        ];
        let picked = pick_device(&devices, |path| match path {
            "/org/razer/device/usb" => Some(27.0),
            _ => None,
        });
        assert_eq!(picked.as_deref(), Some("/org/razer/device/usb"));
    }

    #[test]
    fn keeps_the_first_battery_device_when_none_reports_a_level() {
        let devices = vec![
            entry("/org/razer/device/dongle", true),
            entry("/org/razer/device/usb", true),
        ];
        assert_eq!(
            pick_device(&devices, |_| None).as_deref(),
            Some("/org/razer/device/dongle")
        );
        assert_eq!(pick_device(&[], |_| None), None);
    }

    #[test]
    fn rejects_the_unknown_battery_sentinel() {
        let devices = vec![
            entry("/org/razer/device/a", true),
            entry("/org/razer/device/b", true),
        ];
        let picked = pick_device(&devices, |path| match path {
            "/org/razer/device/a" => Some(-1.0),
            _ => Some(55.0),
        });
        assert_eq!(picked.as_deref(), Some("/org/razer/device/b"));
    }

    #[test]
    fn falls_back_to_a_device_without_a_battery() {
        let devices = vec![entry("/org/razer/device/keyboard", false)];
        assert_eq!(
            pick_device(&devices, |_| None).as_deref(),
            Some("/org/razer/device/keyboard")
        );
    }

    #[test]
    fn candidate_paths_are_unique_and_ordered() {
        let mut candidates = vec!["/a".to_string()];
        push_candidate(&mut candidates, "/b".to_string());
        push_candidate(&mut candidates, "/a".to_string());
        assert_eq!(candidates, vec!["/a".to_string(), "/b".to_string()]);
    }

    #[test]
    fn dpi_pairs_use_the_first_two_values() {
        assert_eq!(dpi_pair(&[800, 1_600]), Some([800, 1_600]));
        assert_eq!(dpi_pair(&[800]), Some([800, 800]));
        assert_eq!(dpi_pair(&[]), None);
        assert_eq!(dpi_pair(&[-1, 800]), None);
    }
}
