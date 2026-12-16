//! What a device can do, derived from its D-Bus introspection document.
//!
//! OpenRazer exposes a different set of interfaces on every device, and even
//! the same interface can differ between models (only wired headsets implement
//! `isCharging`, for example). Parsing the introspection XML keeps the app
//! generic: a control is only drawn when the daemon actually advertises the
//! method behind it.

use std::collections::BTreeSet;

pub const POWER_IFACE: &str = "razer.device.power";
pub const HEADSET_IFACE: &str = "razer.device.audio.headset";
pub const MISC_IFACE: &str = "razer.device.misc";
pub const BRIGHTNESS_IFACE: &str = "razer.device.lighting.brightness";
pub const DPI_IFACE: &str = "razer.device.dpi";
pub const CHROMA_IFACE: &str = "razer.device.lighting.chroma";

/// The subset of OpenRazer the panel knows how to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// `getBattery`.
    pub battery: bool,
    /// `isCharging`; missing on wireless receivers.
    pub charging: bool,
    /// `getIdleTime` + `setIdleTime`.
    pub idle_time: bool,
    /// `getBrightness` + `setBrightness` (0–100, double).
    pub brightness: bool,
    /// `getDPI` + `setDPI`.
    pub dpi: bool,
    /// `getPollRate` + `setPollRate`.
    pub poll_rate: bool,
    /// `getEqualizerPreset` + `setEqualizerPreset`.
    pub equalizer: bool,
    /// `getEqualizerBands` + `setEqualizerBands`.
    pub equalizer_bands: bool,
    /// `getSidetone` + `setSidetone`.
    pub sidetone: bool,
    /// `getMicNoiseCancel` + `setMicNoiseCancel`.
    pub mic_noise_cancel: bool,
    /// `getPowerSaving` + `setPowerSaving`.
    pub power_saving: bool,
    /// `getDeviceMode` + `setDeviceMode`. Registered by the daemon on every
    /// device but only implemented by some drivers, so it is disabled after a
    /// failed read.
    pub device_mode: bool,
    pub static_lighting: bool,
    pub spectrum: bool,
    pub wave: bool,
    pub breathing: bool,
    pub lighting_off: bool,
}

impl Capabilities {
    /// Features a device advertises; used by the UI to decide what to draw.
    pub fn parse(xml: &str) -> Self {
        let methods = methods(xml);
        let has =
            |iface: &str, method: &str| methods.contains(&(iface.to_string(), method.to_string()));
        let both = |iface: &str, get: &str, set: &str| has(iface, get) && has(iface, set);

        Self {
            battery: has(POWER_IFACE, "getBattery"),
            charging: has(POWER_IFACE, "isCharging"),
            idle_time: both(POWER_IFACE, "getIdleTime", "setIdleTime"),
            brightness: both(BRIGHTNESS_IFACE, "getBrightness", "setBrightness"),
            dpi: both(DPI_IFACE, "getDPI", "setDPI"),
            poll_rate: both(MISC_IFACE, "getPollRate", "setPollRate"),
            equalizer: both(HEADSET_IFACE, "getEqualizerPreset", "setEqualizerPreset"),
            equalizer_bands: both(HEADSET_IFACE, "getEqualizerBands", "setEqualizerBands"),
            sidetone: both(HEADSET_IFACE, "getSidetone", "setSidetone"),
            mic_noise_cancel: both(HEADSET_IFACE, "getMicNoiseCancel", "setMicNoiseCancel"),
            power_saving: both(HEADSET_IFACE, "getPowerSaving", "setPowerSaving"),
            device_mode: both(MISC_IFACE, "getDeviceMode", "setDeviceMode"),
            static_lighting: has(CHROMA_IFACE, "setStatic"),
            spectrum: has(CHROMA_IFACE, "setSpectrum"),
            wave: has(CHROMA_IFACE, "setWave"),
            breathing: has(CHROMA_IFACE, "setBreathSingle"),
            lighting_off: has(CHROMA_IFACE, "setNone"),
        }
    }

    /// Whether the panel has anything to show for this device.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether an effect button can be drawn.
    pub fn lighting_effect(&self) -> bool {
        self.static_lighting || self.spectrum || self.wave || self.breathing || self.lighting_off
    }

    /// Whether any lighting control applies.
    pub fn lighting(&self) -> bool {
        self.brightness
            || self.static_lighting
            || self.spectrum
            || self.wave
            || self.breathing
            || self.lighting_off
    }

    /// Whether the headset audio controls apply.
    pub fn audio(&self) -> bool {
        self.equalizer || self.equalizer_bands || self.sidetone || self.mic_noise_cancel
    }

    /// Whether the power section applies.
    pub fn power(&self) -> bool {
        self.idle_time || self.power_saving
    }

    /// Whether the performance (mouse) section applies.
    pub fn performance(&self) -> bool {
        self.dpi || self.poll_rate
    }
}

/// Every `(interface, method)` pair in an introspection document.
fn methods(xml: &str) -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    let mut rest = xml;

    while let Some(start) = rest.find("<interface ") {
        rest = &rest[start + "<interface ".len()..];
        let Some((iface, after_name)) = attribute(rest, "name=\"") else {
            break;
        };
        let body = after_name.split("</interface>").next().unwrap_or("");

        let mut body_rest = body;
        while let Some(method_start) = body_rest.find("<method ") {
            body_rest = &body_rest[method_start + "<method ".len()..];
            let Some((method, after)) = attribute(body_rest, "name=\"") else {
                break;
            };
            found.insert((iface.clone(), method));
            body_rest = after;
        }

        rest = after_name;
    }

    found
}

/// Read `key` (for example `name="`) from the start of a tag.
fn attribute<'a>(text: &'a str, key: &str) -> Option<(String, &'a str)> {
    let at = text.find(key)?;
    let after = &text[at + key.len()..];
    let end = after.find('"')?;
    Some((after[..end].to_string(), &after[end + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUSE: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN">
<node>
  <interface name="org.freedesktop.DBus.Introspectable">
    <method name="Introspect">
      <arg name="xml_data" type="s" direction="out"/>
    </method>
  </interface>
  <interface name="razer.device.misc">
    <method name="getDeviceName"><arg type="s" direction="out"/></method>
    <method name="getDeviceType"><arg type="s" direction="out"/></method>
    <method name="getPollRate"><arg type="i" direction="out"/></method>
    <method name="setPollRate"><arg type="q" direction="in"/></method>
    <method name="getDeviceMode"><arg type="s" direction="out"/></method>
    <method name="setDeviceMode"><arg type="y" direction="in"/><arg type="y" direction="in"/></method>
  </interface>
  <interface name="razer.device.dpi">
    <method name="getDPI"><arg type="ai" direction="out"/></method>
    <method name="setDPI"><arg type="q" direction="in"/><arg type="q" direction="in"/></method>
  </interface>
  <interface name="razer.device.lighting.brightness">
    <method name="getBrightness"><arg type="d" direction="out"/></method>
    <method name="setBrightness"><arg type="d" direction="in"/></method>
  </interface>
  <interface name="razer.device.lighting.chroma">
    <method name="setStatic"><arg type="y" direction="in"/></method>
    <method name="setSpectrum"/>
    <method name="setWave"><arg type="i" direction="in"/></method>
    <method name="setNone"/>
  </interface>
</node>"#;

    const HEADSET: &str = r#"<node>
  <interface name="razer.device.power">
    <method name="getBattery"/>
    <method name="isCharging"/>
    <method name="getIdleTime"/>
    <method name="setIdleTime"/>
  </interface>
  <interface name="razer.device.audio.headset">
    <method name="getEqualizerPreset"/>
    <method name="setEqualizerPreset"/>
    <method name="getSidetone"/>
    <method name="setSidetone"/>
  </interface>
</node>"#;

    #[test]
    fn reads_a_mouse() {
        let caps = Capabilities::parse(MOUSE);
        assert!(caps.dpi);
        assert!(caps.brightness);
        assert!(caps.poll_rate);
        assert!(caps.static_lighting);
        assert!(caps.spectrum);
        assert!(caps.wave);
        assert!(caps.lighting_off);
        assert!(caps.lighting_effect());
        assert!(caps.device_mode);
        assert!(!caps.breathing);
        assert!(!caps.battery);
        assert!(!caps.audio());
        assert!(!caps.power());
        assert!(caps.lighting());
        assert!(caps.performance());
        assert!(!caps.is_empty());
    }

    #[test]
    fn reads_a_headset() {
        let caps = Capabilities::parse(HEADSET);
        assert!(caps.battery);
        assert!(caps.charging);
        assert!(caps.idle_time);
        assert!(caps.equalizer);
        assert!(caps.sidetone);
        assert!(!caps.equalizer_bands);
        assert!(!caps.brightness);
        assert!(!caps.dpi);
        assert!(!caps.lighting());
        assert!(!caps.lighting_effect());
        assert!(!caps.device_mode);
        assert!(!caps.performance());
        assert!(caps.audio());
        assert!(caps.power());
    }

    #[test]
    fn requires_both_halves_of_a_control() {
        // A device that only reports a value cannot be controlled.
        let xml = r#"<node>
            <interface name="razer.device.lighting.brightness">
                <method name="getBrightness"/>
            </interface>
            <interface name="razer.device.power">
                <method name="getIdleTime"/>
            </interface>
            <interface name="razer.device.audio.headset">
                <method name="getSidetone"/>
            </interface>
        </node>"#;
        let caps = Capabilities::parse(xml);
        assert!(!caps.brightness);
        assert!(!caps.idle_time);
        assert!(!caps.sidetone);
        assert!(caps.is_empty());
    }

    #[test]
    fn ignores_unrelated_interfaces() {
        let xml = r#"<node>
            <interface name="org.freedesktop.DBus.Properties">
                <method name="Get"/>
                <method name="Set"/>
            </interface>
        </node>"#;
        assert!(Capabilities::parse(xml).is_empty());
        assert!(Capabilities::parse("").is_empty());
        assert!(Capabilities::parse("<node/>").is_empty());
    }
}
