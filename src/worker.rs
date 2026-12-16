//! Background thread: owns the blocking D-Bus connection, polls the selected
//! device and applies commands coming from the UI and the tray.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::dbus::RazerClient;
use crate::model::{lock, merge_snapshot, Command, DeviceSnapshot, Shared};
use crate::notify::Notifier;

pub fn spawn(
    shared: Shared,
    commands: Receiver<Command>,
    path: Option<String>,
    poll_interval: Duration,
    notifier: Notifier,
) {
    let builder = thread::Builder::new().name("openrazer-worker".to_string());
    builder
        .spawn(move || run(shared, commands, path, poll_interval, notifier))
        .expect("failed to spawn the D-Bus worker thread");
}

fn run(
    shared: Shared,
    commands: Receiver<Command>,
    path: Option<String>,
    poll_interval: Duration,
    notifier: Notifier,
) {
    // `None` means "pick the most useful device"; the picker or `--path` pin a
    // specific device instead.
    let mut selected_path = path;
    let mut client: Option<RazerClient> = None;
    let mut next_poll = Instant::now();

    loop {
        if client.is_none() {
            match RazerClient::connect(selected_path.as_deref()) {
                Ok(connected) => {
                    let devices = connected.devices().to_vec();
                    lock(&shared).devices = devices;
                    client = Some(connected);
                    next_poll = Instant::now();
                }
                Err(err) => {
                    store_error(&shared, err);
                    notifier.notify();
                    next_poll = Instant::now() + poll_interval;
                }
            }
        }

        if let Some(active) = client.as_ref() {
            if Instant::now() >= next_poll {
                let fresh = active.read_snapshot();
                let no_data = !fresh.has_data();
                publish(&shared, fresh);
                notifier.notify();
                // With auto-discovery an empty poll means the selected node is
                // no longer the useful one (a headset switching between the
                // dongle and the wired node, for example), so re-run discovery.
                if no_data && selected_path.is_none() {
                    client = None;
                }
                next_poll = Instant::now() + poll_interval;
            }
        }

        let wait = next_poll.saturating_duration_since(Instant::now());
        let command = match commands.recv_timeout(wait) {
            Ok(command) => command,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };

        match command {
            Command::SelectDevice(path) => {
                selected_path = Some(path);
                client = None;
                // Drop values from the previous device so the window does not
                // show them under the new device's name.
                {
                    let mut state = lock(&shared);
                    state.snapshot = DeviceSnapshot::default();
                    state.revision = state.revision.wrapping_add(1);
                    state.busy = true;
                }
                notifier.notify();
                continue;
            }
            command => {
                let Some(active) = client.as_ref() else {
                    // Connection failed earlier; drop the busy marker and retry
                    // discovery on the next loop.
                    lock(&shared).busy = false;
                    continue;
                };

                let failure = apply(active, &command).err();

                // Read back so the UI shows what the device actually accepted,
                // and start a fresh poll interval so the next loop does not read
                // twice.
                let mut fresh = active.read_snapshot();
                let no_data = !fresh.has_data();
                if let Some(err) = failure {
                    fresh.error = Some(err);
                }
                next_poll = Instant::now() + poll_interval;
                publish(&shared, fresh);
                notifier.notify();

                if no_data && selected_path.is_none() {
                    client = None;
                }
            }
        }
    }
}

fn apply(client: &RazerClient, command: &Command) -> Result<(), String> {
    match command {
        Command::Refresh | Command::SelectDevice(_) => Ok(()),
        Command::SetIdleTime(seconds) => client.set_idle_time(*seconds),
        Command::SetEqPreset(preset) => client.set_eq_preset(*preset),
        Command::SetEqBands(bands) => client.set_eq_bands(bands),
        Command::SetSidetone(level) => client.set_sidetone(*level),
        Command::SetMicNoiseCancel(enabled) => client.set_mic_noise_cancel(*enabled),
        Command::SetPowerSaving(enabled) => client.set_power_saving(*enabled),
        Command::SetBrightness(percent) => client.set_brightness(*percent),
        Command::SetDpi(x, y) => client.set_dpi(*x, *y),
        Command::SetPollRate(hz) => client.set_poll_rate(*hz),
        Command::SetLighting(effect) => client.set_lighting(*effect),
    }
}

fn publish(shared: &Shared, fresh: DeviceSnapshot) {
    let mut state = lock(shared);
    state.snapshot = merge_snapshot(&state.snapshot, fresh);
    state.revision = state.revision.wrapping_add(1);
    state.busy = false;
}

fn store_error(shared: &Shared, message: String) {
    let mut state = lock(shared);
    state.snapshot.error = Some(message);
    state.snapshot.reachable = false;
    state.snapshot.last_update = Some(Instant::now());
    state.revision = state.revision.wrapping_add(1);
    state.busy = false;
}
