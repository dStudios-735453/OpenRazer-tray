//! The control panel window.
//!
//! Sections are drawn from the capabilities the device advertises over
//! D-Bus, so the same window works for a headset, a mouse, a keyboard or any
//! other device the daemon exposes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;
use egui::{Align, Grid, Layout, RichText, Slider};

use crate::autostart;
use crate::model::{
    lock, Command, DeviceEntry, DeviceSnapshot, EqBands, LightingEffect, Shared, EQ_BAND_COUNT,
    EQ_FREQUENCIES, EQ_MAX, EQ_MIN, EQ_PRESETS, POLL_RATES, SIDETONE_MAX,
};
use crate::notify::Notifier;
use crate::theme::{Theme, ThemeMode};

/// The driver rejects `0xFFFF` because it is the unlinked-headset marker.
const IDLE_MAX_SECONDS: u64 = u16::MAX as u64 - 1;
const IDLE_MIN_MINUTES: u32 = 1;
const IDLE_MAX_MINUTES: u32 = (IDLE_MAX_SECONDS / 60) as u32;
const DEFAULT_IDLE_MINUTES: u32 = 15;
const DEFAULT_MAX_DPI: u16 = 30_000;

pub struct ControlApp {
    shared: Shared,
    commands: Sender<Command>,
    open_requested: Arc<AtomicBool>,
    last_revision: Option<u64>,
    theme: Theme,
    notifier: Notifier,
    autostart_enabled: bool,
    autostart_error: Option<String>,
    theme_error: Option<String>,
    /// Device path shown by the picker, updated as soon as the user picks one.
    selected_device: Option<String>,

    /// Last value known to be on the device, in minutes.
    idle_minutes: u32,
    /// Text in the "Sleep after" box; may be invalid while it is being edited.
    idle_input: String,
    sidetone: u8,
    mic_noise_cancel: bool,
    power_saving: bool,
    eq_preset: u8,
    eq_bands: EqBands,
    brightness: u8,
    dpi: [u16; 2],
    poll_rate: u16,
    lighting_color: [u8; 3],
}

impl ControlApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        shared: Shared,
        commands: Sender<Command>,
        open_requested: Arc<AtomicBool>,
        notifier: Notifier,
    ) -> Self {
        notifier.attach_ctx(cc.egui_ctx.clone());
        let theme = Theme::install(&cc.egui_ctx);
        let selection = theme.palette().selection;
        let lighting_color = [selection.r(), selection.g(), selection.b()];

        let snapshot = lock(&shared).snapshot.clone();
        let mut app = Self {
            shared,
            commands,
            open_requested,
            last_revision: None,
            theme,
            notifier,
            autostart_enabled: autostart::is_enabled(),
            autostart_error: None,
            theme_error: None,
            selected_device: None,
            idle_minutes: DEFAULT_IDLE_MINUTES,
            idle_input: DEFAULT_IDLE_MINUTES.to_string(),
            sidetone: 0,
            mic_noise_cancel: false,
            power_saving: false,
            eq_preset: 0,
            eq_bands: [0; EQ_BAND_COUNT],
            brightness: 100,
            dpi: [800, 800],
            poll_rate: 1_000,
            lighting_color,
        };
        app.sync_from_snapshot(&snapshot);
        app
    }

    /// Copy device values into the editable controls.
    ///
    /// Called only when the worker publishes a new snapshot and the user is not
    /// currently dragging something, so a poll cannot overwrite an in-flight
    /// edit.
    fn sync_from_snapshot(&mut self, snapshot: &DeviceSnapshot) {
        if let Some(path) = &snapshot.device_path {
            if self.selected_device.as_deref() != Some(path.as_str()) {
                self.reset_for_device();
            }
            self.selected_device = Some(path.clone());
        }
        if let Some(seconds) = snapshot.idle_time {
            let minutes = ((seconds / 60) as u32).clamp(IDLE_MIN_MINUTES, IDLE_MAX_MINUTES);
            // Keep an edit that is still in progress: typing is not covered by
            // the "pointer is busy" guard in `ui`.
            let pending = self.idle_input_value() != Some(self.idle_minutes);
            self.idle_minutes = minutes;
            if !pending {
                self.idle_input = minutes.to_string();
            }
        }
        if let Some(level) = snapshot.sidetone {
            self.sidetone = level.min(SIDETONE_MAX);
        }
        if let Some(enabled) = snapshot.mic_noise_cancel {
            self.mic_noise_cancel = enabled;
        }
        if let Some(enabled) = snapshot.power_saving {
            self.power_saving = enabled;
        }
        if let Some(preset) = snapshot.eq_preset {
            self.eq_preset = preset;
        }
        if let Some(bands) = snapshot.eq_bands {
            self.eq_bands = bands;
        }
        if let Some(value) = snapshot.brightness {
            self.brightness = value.round().clamp(0.0, 100.0) as u8;
        }
        if let Some(dpi) = snapshot.dpi {
            self.dpi = dpi;
        }
        if let Some(rate) = snapshot.poll_rate.filter(|rate| *rate > 0) {
            self.poll_rate = rate;
        }
    }

    /// Forget editable values that belonged to the previous device so they
    /// cannot leak into the new device's controls while it is being connected.
    fn reset_for_device(&mut self) {
        self.idle_minutes = DEFAULT_IDLE_MINUTES;
        self.idle_input = DEFAULT_IDLE_MINUTES.to_string();
        self.sidetone = 0;
        self.mic_noise_cancel = false;
        self.power_saving = false;
        self.eq_preset = 0;
        self.eq_bands = [0; EQ_BAND_COUNT];
        self.brightness = 100;
        self.dpi = [800, 800];
        self.poll_rate = 1_000;
    }

    /// The value typed into the sleep box, if it is a whole number of minutes
    /// the driver accepts.
    fn idle_input_value(&self) -> Option<u32> {
        parse_idle_minutes(&self.idle_input)
    }

    /// Whether the box holds an edit that has not been sent yet.
    fn idle_pending(&self) -> bool {
        self.idle_input_value() != Some(self.idle_minutes)
    }

    fn send(&self, command: Command) {
        lock(&self.shared).busy = true;
        let _ = self.commands.send(command);
    }

    fn show_open_request(&self, ctx: &egui::Context) {
        if self.open_requested.swap(false, Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn header(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &DeviceSnapshot,
        devices: &[DeviceEntry],
        busy: bool,
    ) {
        let title = snapshot
            .device_name
            .clone()
            .or_else(|| snapshot.device_type.clone())
            .unwrap_or_else(|| "OpenRazer device".to_string());
        let subtitle = match (&snapshot.device_name, &snapshot.device_type) {
            (Some(_), Some(kind)) => format!("{kind} · OpenRazer"),
            _ => "OpenRazer device control".to_string(),
        };

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(title);
                ui.label(RichText::new(subtitle).small().weak());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button("Refresh")
                    .on_hover_text("Read the current values from the device")
                    .clicked()
                {
                    self.send(Command::Refresh);
                }
                if busy {
                    ui.spinner();
                }
            });
        });

        if devices.len() > 1 {
            let current_path = self
                .selected_device
                .clone()
                .or_else(|| snapshot.device_path.clone());
            let current_label = current_path
                .as_deref()
                .and_then(|path| devices.iter().find(|entry| entry.path == path))
                .map(DeviceEntry::label)
                .unwrap_or_else(|| "Select device".to_string());

            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label("Device");
                egui::ComboBox::from_id_salt("device-picker")
                    .selected_text(current_label)
                    .show_ui(ui, |ui| {
                        for entry in devices {
                            let selected = current_path.as_deref() == Some(entry.path.as_str());
                            if ui.selectable_label(selected, entry.label()).clicked() && !selected {
                                self.selected_device = Some(entry.path.clone());
                                self.reset_for_device();
                                self.send(Command::SelectDevice(entry.path.clone()));
                            }
                        }
                    });
            });
        }
    }

    fn battery_card(&self, ui: &mut egui::Ui, snapshot: &DeviceSnapshot) {
        let percent = snapshot.battery_percent();
        let fraction = percent.map_or(0.0, |value| f32::from(value) / 100.0);
        let palette = self.theme.palette();
        let color = palette.battery_color(percent, snapshot.charging == Some(true));

        let frame = egui::Frame::group(ui.style()).inner_margin(14.0);
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let label = percent.map_or_else(|| "—".to_string(), |value| format!("{value}%"));
                ui.label(RichText::new(label).size(34.0).color(color));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    // Without a battery reading the link is down, so the
                    // charging flag (a receiver reports `false`) means nothing.
                    let charging = match (snapshot.charging, percent) {
                        (_, None) if snapshot.capabilities.charging => "Device unavailable",
                        (_, None) => "Battery unavailable",
                        (Some(true), _) => "Charging",
                        (Some(false), _) => "On battery",
                        (None, _) => "Charging state unavailable",
                    };
                    ui.label(RichText::new(charging).size(22.0).color(palette.text));
                    ui.label(
                        RichText::new(format!(
                            "Last updated {}",
                            snapshot
                                .last_update
                                .map(|when| relative_time(when.elapsed().as_secs()))
                                .unwrap_or_else(|| "never".to_string())
                        ))
                        .small()
                        .weak(),
                    );
                });
            });
            ui.add(
                // The percentage is already in the heading above, so the bar
                // only shows the level.
                egui::ProgressBar::new(fraction)
                    .desired_width(ui.available_width())
                    .fill(color),
            );
            if percent.is_none() || !snapshot.reachable {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "The device is not reporting a battery level, so these may be the \
                         last known values. It may be switched off, out of range, or the \
                         daemon may be restarting.",
                    )
                    .color(palette.neutral),
                );
            }
        });
    }

    fn power_section(&mut self, ui: &mut egui::Ui, snapshot: &DeviceSnapshot) {
        let caps = snapshot.capabilities;
        ui.heading("Power");
        ui.add_space(2.0);

        if caps.idle_time {
            ui.horizontal_wrapped(|ui| {
                ui.label("Sleep after");
                let response = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.idle_input)
                            .desired_width(78.0)
                            .hint_text("15"),
                    )
                    .on_hover_text(format!(
                        "Idle minutes before the device powers down ({IDLE_MIN_MINUTES}–{IDLE_MAX_MINUTES})"
                    ));
                ui.label("min");

                let typed = self.idle_input_value();
                let apply = ui.add_enabled(
                    typed.is_some() && self.idle_pending(),
                    egui::Button::new("Apply"),
                );
                // Enter submits straight from the field.
                let submitted =
                    response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if let Some(minutes) = typed.filter(|_| apply.clicked() || submitted) {
                    self.idle_minutes = minutes;
                    self.send(Command::SetIdleTime(u64::from(minutes) * 60));
                }

                if ui
                    .button("Reset")
                    .on_hover_text("Reset to the factory default (15 min)")
                    .clicked()
                {
                    self.idle_minutes = DEFAULT_IDLE_MINUTES;
                    self.idle_input = DEFAULT_IDLE_MINUTES.to_string();
                    self.send(Command::SetIdleTime(
                        u64::from(DEFAULT_IDLE_MINUTES) * 60,
                    ));
                }
            });

            if self.idle_input_value().is_none() {
                ui.label(
                    RichText::new(format!(
                        "Enter a whole number of minutes from {IDLE_MIN_MINUTES} to {IDLE_MAX_MINUTES}."
                    ))
                    .small()
                    .color(self.theme.palette().negative),
                );
            }

            ui.label(
                RichText::new(match snapshot.idle_time {
                    Some(seconds) => format!("Currently set to {}", format_duration(seconds)),
                    None => "Idle timer unavailable".to_string(),
                })
                .small()
                .weak(),
            );
        }

        if caps.power_saving {
            if caps.idle_time {
                ui.add_space(4.0);
            }
            if ui
                .checkbox(&mut self.power_saving, "Power saving")
                .on_hover_text("Let the device reduce power when idle")
                .changed()
            {
                self.send(Command::SetPowerSaving(self.power_saving));
            }
        }
    }

    fn audio_section(&mut self, ui: &mut egui::Ui, snapshot: &DeviceSnapshot) {
        let caps = snapshot.capabilities;
        ui.heading("Audio");
        ui.add_space(2.0);

        if caps.equalizer {
            ui.label("Equalizer preset");
            ui.horizontal_wrapped(|ui| {
                for (index, label) in EQ_PRESETS.iter().enumerate() {
                    let preset = index as u8;
                    if ui
                        .selectable_label(self.eq_preset == preset, *label)
                        .clicked()
                        && self.eq_preset != preset
                    {
                        self.eq_preset = preset;
                        self.send(Command::SetEqPreset(preset));
                    }
                }
            });
            if self.eq_preset as usize >= EQ_PRESETS.len() {
                ui.label(RichText::new("Custom equalizer").small().weak());
            }
            if snapshot.eq_preset != Some(self.eq_preset) {
                ui.label(
                    RichText::new("Preset change is waiting for the device…")
                        .small()
                        .weak(),
                );
            }
        }

        if caps.equalizer_bands {
            if caps.equalizer {
                ui.add_space(6.0);
            }
            ui.label("10-band equalizer (dB)");
            ui.label(
                RichText::new(
                    "Changes overwrite the active preset. Use a preset button to restore it.",
                )
                .small()
                .weak(),
            );

            Grid::new("razer-eq-bands")
                .num_columns(2)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    for (index, band) in self.eq_bands.iter_mut().enumerate() {
                        ui.add_sized(
                            [64.0, 22.0],
                            egui::Label::new(
                                RichText::new(format_frequency(EQ_FREQUENCIES[index]))
                                    .small()
                                    .weak(),
                            ),
                        );
                        ui.add(
                            Slider::new(band, EQ_MIN..=EQ_MAX)
                                .step_by(1.0)
                                .show_value(true),
                        );
                        ui.end_row();
                    }
                });

            ui.horizontal(|ui| {
                if ui.button("Apply bands").clicked() {
                    self.send(Command::SetEqBands(self.eq_bands));
                }
                if ui
                    .button("Flatten")
                    .on_hover_text("Set every band to 0 dB")
                    .clicked()
                {
                    self.eq_bands = [0; EQ_BAND_COUNT];
                    self.send(Command::SetEqBands(self.eq_bands));
                }
                let device_bands = snapshot.eq_bands;
                if device_bands.is_some() && device_bands != Some(self.eq_bands) {
                    ui.label(RichText::new("unsaved changes").small().weak());
                }
            });
        }

        if caps.sidetone {
            if caps.equalizer || caps.equalizer_bands {
                ui.add_space(8.0);
            }
            ui.label("Sidetone");
            let response = ui
                .add(
                    Slider::new(&mut self.sidetone, 0..=SIDETONE_MAX)
                        .step_by(1.0)
                        .custom_formatter(|value, _| {
                            if value <= 0.0 {
                                "Off".to_string()
                            } else {
                                format!("{value:.0}")
                            }
                        }),
                )
                .on_hover_text("How much of your own voice you hear in the headset");
            if response.drag_stopped() || (response.changed() && !response.dragged()) {
                self.send(Command::SetSidetone(self.sidetone));
            }
            ui.label(
                RichText::new(if self.sidetone == 0 {
                    "Sidetone is off".to_string()
                } else {
                    format!("Sidetone level {} of {}", self.sidetone, SIDETONE_MAX)
                })
                .small()
                .weak(),
            );
        }

        if caps.mic_noise_cancel {
            if caps.equalizer || caps.equalizer_bands || caps.sidetone {
                ui.add_space(4.0);
            }
            if ui
                .checkbox(&mut self.mic_noise_cancel, "Microphone noise cancellation")
                .changed()
            {
                self.send(Command::SetMicNoiseCancel(self.mic_noise_cancel));
            }
        }
    }

    fn performance_section(&mut self, ui: &mut egui::Ui, snapshot: &DeviceSnapshot) {
        let caps = snapshot.capabilities;
        ui.heading("Performance");
        ui.add_space(2.0);

        if caps.dpi {
            let max = snapshot.max_dpi.unwrap_or(DEFAULT_MAX_DPI).max(100);
            ui.label("DPI");
            ui.horizontal_wrapped(|ui| {
                ui.label("X");
                ui.add(
                    egui::DragValue::new(&mut self.dpi[0])
                        .range(100..=max)
                        .speed(25.0),
                );
                ui.label("Y");
                ui.add(
                    egui::DragValue::new(&mut self.dpi[1])
                        .range(100..=max)
                        .speed(25.0),
                );
                let dirty = snapshot.dpi != Some(self.dpi);
                if ui
                    .add_enabled(dirty, egui::Button::new("Apply DPI"))
                    .clicked()
                {
                    self.send(Command::SetDpi(self.dpi[0], self.dpi[1]));
                }
            });
            if let Some(max_dpi) = snapshot.max_dpi {
                ui.label(
                    RichText::new(format!("Supported up to {max_dpi} DPI"))
                        .small()
                        .weak(),
                );
            }
        }

        if caps.poll_rate {
            if caps.dpi {
                ui.add_space(6.0);
            }
            ui.label("Polling rate");
            ui.horizontal_wrapped(|ui| {
                for rate in POLL_RATES {
                    let selected = snapshot.poll_rate == Some(rate);
                    if ui
                        .selectable_label(selected, format!("{rate} Hz"))
                        .clicked()
                        && !selected
                    {
                        self.poll_rate = rate;
                        self.send(Command::SetPollRate(rate));
                    }
                }
            });
            if let Some(rate) = snapshot.poll_rate {
                if !POLL_RATES.contains(&rate) {
                    ui.label(
                        RichText::new(format!("Currently set to {rate} Hz"))
                            .small()
                            .weak(),
                    );
                }
            }
        }
    }

    fn lighting_section(&mut self, ui: &mut egui::Ui, snapshot: &DeviceSnapshot) {
        let caps = snapshot.capabilities;
        ui.heading("Lighting");
        ui.add_space(2.0);

        if caps.brightness {
            ui.label("Brightness");
            let response = ui.add(
                Slider::new(&mut self.brightness, 0..=100)
                    .step_by(1.0)
                    .suffix("%"),
            );
            if response.drag_stopped() || (response.changed() && !response.dragged()) {
                self.send(Command::SetBrightness(self.brightness));
            }
        }

        if caps.lighting_effect() {
            if caps.brightness {
                ui.add_space(6.0);
            }
            ui.label("Effect");
            ui.horizontal_wrapped(|ui| {
                if caps.static_lighting || caps.breathing {
                    ui.label("Color");
                    ui.color_edit_button_srgb(&mut self.lighting_color);
                }
                if caps.static_lighting && ui.button("Static").clicked() {
                    self.send(Command::SetLighting(LightingEffect::Static(
                        self.lighting_color,
                    )));
                }
                if caps.breathing && ui.button("Breathing").clicked() {
                    self.send(Command::SetLighting(LightingEffect::Breathing(
                        self.lighting_color,
                    )));
                }
                if caps.spectrum && ui.button("Spectrum").clicked() {
                    self.send(Command::SetLighting(LightingEffect::Spectrum));
                }
                if caps.wave && ui.button("Wave").clicked() {
                    self.send(Command::SetLighting(LightingEffect::Wave));
                }
                if caps.lighting_off && ui.button("Off").clicked() {
                    self.send(Command::SetLighting(LightingEffect::Off));
                }
            });
        }
    }

    fn settings_section(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        egui::CollapsingHeader::new("Settings")
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Theme");
                    for mode in ThemeMode::ALL {
                        let selected = self.theme.mode() == mode;
                        if ui.selectable_label(selected, mode.label()).clicked() && !selected {
                            match self.theme.set_mode(mode, ui.ctx()) {
                                Ok(()) => self.theme_error = None,
                                Err(err) => self.theme_error = Some(err),
                            }
                            self.notifier.notify();
                        }
                    }
                });
                ui.label(
                    RichText::new(
                        "System follows the desktop color scheme; Light and Dark override it.",
                    )
                    .small()
                    .weak(),
                );
                if let Some(err) = &self.theme_error {
                    ui.add(
                        egui::Label::new(
                            RichText::new(err)
                                .small()
                                .color(self.theme.palette().negative),
                        )
                        .wrap(),
                    );
                }

                ui.add_space(4.0);
                let mut desired = self.autostart_enabled;
                let changed = ui
                    .checkbox(
                        &mut desired,
                        "Start automatically at login (hidden in tray)",
                    )
                    .on_hover_text(
                        "Creates an XDG autostart entry that launches the tray icon without \
                         opening this window",
                    )
                    .changed();
                if changed {
                    match autostart::set_enabled(desired) {
                        Ok(()) => {
                            self.autostart_enabled = desired;
                            self.autostart_error = None;
                        }
                        Err(err) => {
                            self.autostart_enabled = autostart::is_enabled();
                            self.autostart_error = Some(err);
                        }
                    }
                }
                if let Some(path) = autostart::autostart_path() {
                    ui.label(
                        RichText::new(format!("Autostart entry: {}", path.display()))
                            .small()
                            .weak(),
                    );
                }
                if let Some(err) = &self.autostart_error {
                    ui.add(
                        egui::Label::new(
                            RichText::new(err)
                                .small()
                                .color(self.theme.palette().negative),
                        )
                        .wrap(),
                    );
                }
            });
    }

    fn info_section(&self, ui: &mut egui::Ui, snapshot: &DeviceSnapshot) {
        let mut rows: Vec<(&str, String)> = Vec::new();
        if let Some(name) = &snapshot.device_name {
            rows.push(("Name", name.clone()));
        }
        if let Some(kind) = &snapshot.device_type {
            rows.push(("Type", kind.clone()));
        }
        if let Some(serial) = &snapshot.serial {
            rows.push(("Serial", serial.clone()));
        }
        if let Some(firmware) = &snapshot.firmware {
            rows.push(("Firmware", firmware.clone()));
        }
        if let Some(mode) = &snapshot.device_mode {
            rows.push(("Mode", format_device_mode(mode)));
        }
        if let Some(path) = &snapshot.device_path {
            rows.push(("D-Bus path", path.clone()));
        }
        if rows.is_empty() {
            return;
        }

        ui.add_space(4.0);
        egui::CollapsingHeader::new("Device information")
            .default_open(false)
            .show(ui, |ui| {
                Grid::new("device-info")
                    .num_columns(2)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        for (label, value) in rows {
                            ui.label(RichText::new(label).small().weak());
                            ui.add(egui::Label::new(RichText::new(value).small()).wrap());
                            ui.end_row();
                        }
                    });
            });
    }

    fn error_section(&self, ui: &mut egui::Ui, snapshot: &DeviceSnapshot) {
        if snapshot.capabilities.is_empty() && snapshot.device_path.is_some() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("This device does not advertise any controls supported by this app.")
                    .color(self.theme.palette().neutral),
            );
        } else if !snapshot.reachable && snapshot.has_data() && !snapshot.capabilities.battery {
            ui.add_space(4.0);
            ui.label(
                RichText::new("The device did not respond; showing the last known values.")
                    .color(self.theme.palette().neutral),
            );
        }

        if let Some(error) = &snapshot.error {
            if error.is_empty() {
                return;
            }
            if snapshot.device_path.is_none() && !snapshot.has_data() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(error)
                            .small()
                            .color(self.theme.palette().negative),
                    )
                    .wrap(),
                );
                return;
            }
            ui.add_space(4.0);
            egui::CollapsingHeader::new("Connection details")
                .default_open(false)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(error)
                                .small()
                                .color(self.theme.palette().negative),
                        )
                        .wrap(),
                    );
                });
        }
    }

    fn footer(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Hide to tray").clicked() {
                hide_to_tray(ui.ctx());
            }
            if ui.button("Quit").clicked() {
                std::process::exit(0);
            }
        });
        ui.label(
            RichText::new("Closing this window hides it; use Quit to exit.")
                .small()
                .weak(),
        );
    }
}

impl eframe::App for ControlApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // This also runs while the window is hidden, so the tray can bring it back.
        self.show_open_request(ctx);

        // Follow live scheme switches (Plasma rewrites `kdeglobals`).
        if self.theme.poll(ctx) {
            self.notifier.notify();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Keep the relative "last updated" timestamp moving.
        ctx.request_repaint_after(Duration::from_secs(1));

        if ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            hide_to_tray(&ctx);
        }

        let (revision, snapshot, devices, busy) = {
            let state = lock(&self.shared);
            (
                state.revision,
                state.snapshot.clone(),
                state.devices.clone(),
                state.busy,
            )
        };
        if self.last_revision != Some(revision) && !ctx.egui_is_using_pointer() {
            self.sync_from_snapshot(&snapshot);
            self.last_revision = Some(revision);
        }

        // Keep the buttons reachable without scrolling: the settings above them
        // are taller than the default window on most setups.
        egui::Panel::bottom("footer").show(ui, |ui| self.footer(ui));

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.header(ui, &snapshot, &devices, busy);
                    ui.add_space(6.0);
                    if snapshot.capabilities.battery {
                        self.battery_card(ui, &snapshot);
                        ui.add_space(8.0);
                    }
                    let caps = snapshot.capabilities;
                    if caps.power() {
                        self.power_section(ui, &snapshot);
                        ui.add_space(8.0);
                    }
                    if caps.audio() {
                        self.audio_section(ui, &snapshot);
                        ui.add_space(8.0);
                    }
                    if caps.performance() {
                        self.performance_section(ui, &snapshot);
                        ui.add_space(8.0);
                    }
                    if caps.lighting() {
                        self.lighting_section(ui, &snapshot);
                        ui.add_space(8.0);
                    }
                    self.settings_section(ui);
                    self.info_section(ui, &snapshot);
                    self.error_section(ui, &snapshot);
                });
        });
    }
}

/// Hide the window without ending the process.
///
/// X11 unmaps the window. winit's Wayland backend silently ignores
/// `Visible(false)`, so also request minimization; the app is normally started
/// through XWayland for exactly this reason (see `main::prefer_x11`).
fn hide_to_tray(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
}

fn format_frequency(hz: u32) -> String {
    if hz >= 1_000 {
        format!("{}k", hz / 1_000)
    } else {
        hz.to_string()
    }
}

fn format_duration(seconds: u64) -> String {
    if seconds == 0 {
        return "immediately".to_string();
    }
    if seconds < 60 {
        return format!("{seconds} s");
    }
    let minutes = seconds / 60;
    let rest = seconds % 60;
    if rest == 0 {
        format!("{minutes} min")
    } else {
        format!("{minutes} min {rest} s")
    }
}

fn relative_time(seconds: u64) -> String {
    if seconds < 2 {
        "just now".to_string()
    } else if seconds < 60 {
        format!("{seconds} s ago")
    } else if seconds < 3_600 {
        format!("{} min ago", seconds / 60)
    } else {
        format!("{} h ago", seconds / 3_600)
    }
}

fn format_device_mode(raw: &str) -> String {
    match raw {
        "3:0" => "Driver mode (3:0)".to_string(),
        "0:0" => "Device mode (0:0)".to_string(),
        other => other.to_string(),
    }
}

/// Parse what was typed into the sleep box, rejecting values the driver would
/// refuse instead of silently clamping them.
fn parse_idle_minutes(text: &str) -> Option<u32> {
    let minutes: u32 = text.trim().parse().ok()?;
    (IDLE_MIN_MINUTES..=IDLE_MAX_MINUTES)
        .contains(&minutes)
        .then_some(minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(0), "immediately");
        assert_eq!(format_duration(45), "45 s");
        assert_eq!(format_duration(900), "15 min");
        assert_eq!(format_duration(905), "15 min 5 s");
    }

    #[test]
    fn formats_frequencies() {
        assert_eq!(format_frequency(31), "31");
        assert_eq!(format_frequency(500), "500");
        assert_eq!(format_frequency(1_000), "1k");
        assert_eq!(format_frequency(16_000), "16k");
    }

    #[test]
    fn formats_device_modes() {
        assert_eq!(format_device_mode("3:0"), "Driver mode (3:0)");
        assert_eq!(format_device_mode("0:0"), "Device mode (0:0)");
        assert_eq!(format_device_mode("7:1"), "7:1");
    }

    #[test]
    fn relative_time_stays_readable() {
        assert_eq!(relative_time(0), "just now");
        assert_eq!(relative_time(12), "12 s ago");
        assert_eq!(relative_time(120), "2 min ago");
        assert_eq!(relative_time(7_200), "2 h ago");
    }

    #[test]
    fn idle_bounds_fit_the_driver() {
        // The UI works in whole minutes, so the largest selectable value is
        // slightly below the driver limit rather than exactly on it.
        assert!(u64::from(IDLE_MAX_MINUTES) * 60 <= IDLE_MAX_SECONDS);
        assert!(u64::from(IDLE_MAX_MINUTES) * 60 > IDLE_MAX_SECONDS - 60);
        assert_eq!(IDLE_MAX_MINUTES, 1_092);
    }

    #[test]
    fn idle_input_requires_a_whole_number_in_range() {
        assert_eq!(parse_idle_minutes("15"), Some(15));
        assert_eq!(parse_idle_minutes(" 900 "), Some(900));
        assert_eq!(parse_idle_minutes("0"), None);
        assert_eq!(parse_idle_minutes("1093"), None);
        assert_eq!(parse_idle_minutes("-5"), None);
        assert_eq!(parse_idle_minutes("15.5"), None);
        assert_eq!(parse_idle_minutes("15 min"), None);
        assert_eq!(parse_idle_minutes(""), None);
    }
}
