# OpenRazer-tray

A small native tray app and control panel for devices managed by the
[OpenRazer](https://openrazer.github.io/) daemon on Linux. It talks to the
daemon over the user session D-Bus, so the OpenRazer daemon and kernel driver
must already work on the machine.

The app is not tied to one model. It reads each device's D-Bus introspection
document to discover which controls the daemon actually advertises, and only
draws the sections and buttons that device supports. If several OpenRazer
devices are present, a device picker in the window (and a Device submenu in the
tray) switches between them.

The tray icon is a circular battery gauge for devices that report a battery:
the ring fills clockwise with the current level, the color follows the level
(and the theme's active color while charging), and the percentage is drawn in
the middle. For devices without a battery it shows a dim ring with a question
mark. Left-clicking it opens the control panel; right-clicking gives a quick
menu with the actions supported by the selected device (opening the window,
refreshing, equalizer preset, sidetone, microphone noise cancellation, power
saving, brightness, lighting off, and quitting).

## Features

![Control panel](docs/screenshot.png)

- Battery percentage, charging state and last-updated time for devices that
  report a battery, polled in the background every 30 seconds by default.
- Sleep timer (`getIdleTime` / `setIdleTime`), typed in whole minutes in a real
  text box; Enter or **Apply** sends it, and invalid values are rejected with a
  visible hint instead of being clamped silently.
- Headset audio controls: sidetone level, microphone noise cancellation,
  equalizer presets (Default, Game, Music, Movie) and the 10-band equalizer in
  dB (`-6..=6`).
- Generic device controls: brightness, DPI, polling rate, lighting effects
  (off, static, breathing, spectrum, wave) and power saving, each shown only
  when the device advertises it.
- Read-only device information (name, type, serial, firmware, driver/device
  mode and D-Bus path), plus the connection error details when a poll fails.
- Closing the window hides it to the tray instead of quitting; the tray menu's
  **Quit** exits the process.
- Graceful handling of a device that is switched off, asleep or out of range:
  the last known values stay visible with a warning and connection errors are
  shown in the window. The daemon's device list is refreshed on every poll, so
  hot-plugged devices and a headset moving between its wired and wireless nodes
  update the picker and automatic selection without restarting the app.
- Follows the desktop color scheme (or a forced Light/Dark choice) instead of
  shipping a fixed palette, with a larger type scale for 4K panels. The
  **Settings** section offers a **Theme** choice: System, Light or Dark.
- Settings checkbox to start automatically at login, hidden in the tray. It
  writes or removes the XDG autostart entry
  `$XDG_CONFIG_HOME/autostart/openrazer-tray.desktop` (normally under
  `~/.config/autostart`). On Snap installs connect the plug first with
  `sudo snap connect openrazer-tray:autostart`; the Flatpak manifest already
  grants access to `xdg-config/autostart`.

## Appearance

The **Theme** choice in Settings has three options:

- **System** (default) follows the active KDE color scheme, read from
  `$XDG_CONFIG_HOME/kdeglobals` (normally `~/.config/kdeglobals`): window,
  view, button, selection, tooltip and the positive/neutral/negative/active
  foreground colors. The file is watched, so switching the Plasma scheme while
  the window or tray icon is visible updates both live. On desktops without a
  KDE scheme it falls back to egui's own dark or light visuals, selected from
  the system's dark/light preference.
- **Light** always uses egui's built-in light palette.
- **Dark** always uses egui's built-in dark palette.

Light and Dark ignore desktop scheme changes until System is selected again.
The choice is saved in
`$XDG_CONFIG_HOME/openrazer-tray/settings.ini` (normally
`~/.config/openrazer-tray/settings.ini`, or the app's private config directory
under Flatpak/Snap) and restored on the next launch.

If a KDE scheme defines no success/warning/error color, the app uses readable
mid-tone defaults for those three states only.

The type scale is 24 pt headings, 20 pt body/buttons and 16 pt small text, and
the spacing, checkbox icons and slider widths scale with it.

## Requirements

### Linux packages (Arch / CachyOS)

OpenRazer itself:

```sh
# openrazer-daemon and the DKMS driver are in the AUR on Arch
yay -S openrazer-daemon openrazer-driver-dkms
```

Build/runtime libraries for this app:

```sh
sudo pacman -S --needed rust pkgconf dbus libxkbcommon wayland libx11 libxcursor libxrandr libxi mesa
```

On Debian/Ubuntu the equivalents are `libdbus-1-dev pkg-config
libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev
libxi-dev libgl1-mesa-dev`.

### OpenRazer service

Make sure the daemon is running in your user session:

```sh
systemctl --user enable --now openrazer-daemon.service
systemctl --user status openrazer-daemon.service
```

At least one device should appear under `/org/razer/device/` on the session bus:

```sh
busctl --user tree org.razer
```

> **Note:** the Razer BlackShark V3 X HyperSpeed (`1532:057C` wired,
> `1532:057D` dongle) is not in upstream OpenRazer yet, so it was developed and
> verified against a build that carries the device support. The app itself only
> calls standard OpenRazer interfaces and discovers capabilities at runtime, so
> no app change is expected once the support is upstream. This project was
> originally written for that headset and is now general over OpenRazer devices.

### Tray host

The tray is a StatusNotifierItem. KDE Plasma's `plasmashell` supports it out of
the box. On desktops without native support install an SNI host such as
`snixembed` (Xfce/Openbox) or the AppIndicator extension (GNOME). Without a
host the control panel still works; only the tray icon is missing.

### Display server

The window intentionally runs through XWayland even under a Wayland session:
native Wayland clients cannot reliably hide to the tray and be shown again, so
"Hide to tray", the window close button and the tray's **Open** action would do
nothing useful. The app therefore drops `WAYLAND_DISPLAY` when `DISPLAY` is
also set and logs a line saying so. XWayland is part of every mainstream
Wayland compositor (KDE Plasma, GNOME, wlroots).

Set `OPENRAZER_TRAY_NATIVE_WAYLAND=1` to keep native Wayland. The app then
still works, but the window can only be minimized, not restored from the tray.

## Installing

### Arch Linux

```sh
yay -S openrazer-tray
```

## Build and run

```sh
cargo build --release
cargo run --release
```

Arguments:

```sh
cargo run --release -- --poll 60
cargo run --release -- --serial <SERIAL>
cargo run --release -- --path /org/razer/device/<SERIAL>
cargo run --release -- --help
```

| Option              | Meaning                                           |
| ------------------- | ------------------------------------------------- |
| `--poll <SECONDS>`  | Poll interval, 5–3600 seconds (default 30).       |
| `--serial <SERIAL>` | Shortcut for `--path /org/razer/device/<SERIAL>`. |
| `--path <PATH>`     | Explicit D-Bus object path of the device.         |
| `--hidden`          | Start with the control panel hidden in the tray.  |
| `-h`, `--help`      | Show usage.                                       |
| `-V`, `--version`   | Show the version.                                 |

Without `--path`/`--serial` a device is auto-discovered. The app asks
`razer.devices.getDevices` on `/org/razer` for the serial list; if the daemon
does not answer that call, the children of `/org/razer/device` are
introspected instead. Every candidate is introspected for the interfaces it
exposes, and the first device that actually reports a battery reading is
preferred; otherwise the first device that advertises a battery, and finally
the first device at all, so a wired mouse or keyboard still opens.

A headset such as the BlackShark V3 X exposes up to two objects (USB-wired and
wireless dongle) that can change state independently as the cable is plugged or
unplugged. When the selected device stops reporting any values the app keeps
the last known values with a warning and re-discovers the device on the next
poll, following the live link. Devices without a battery never trigger that
re-discovery and stay selected.

The Device picker and tray Device submenu list every device the daemon
reports; choosing one pins it until the app exits.

The release binary is `target/release/openrazer-tray`. The only saved setting
is the theme choice in `$XDG_CONFIG_HOME/openrazer-tray/settings.ini`; use the
command-line options above for the rest, or the **Settings** checkbox to create
a desktop autostart entry.

## Packaging

Ready-to-adapt manifests live under `pkg_mgr/` for Arch (`arch/PKGBUILD`),
Void (`void/template`), Snap (`snap/snapcraft.yaml`), Flatpak
(`flatpak/org.dStudios.openrazer-tray.yaml`), Fedora/DNF
(`dnf/openrazer-tray.spec`) and Debian/apt (`apt/debian/`), all installing the
shared desktop entry and icon from `assets/`. They reference the `v0.1.0`
release tag of the project repository; see `pkg_mgr/README.md` for build
commands and release-time checksum/version updates.

## D-Bus API used

Destination `org.razer`, all calls on the selected device's object path. The
app introspects each device first and only calls methods it advertises.

| Interface                          | Methods                                                                                                                                                                                                                             |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `razer.devices` (`/org/razer`)     | `getDevices` (`as`), used for discovery                                                                                                                                                                                             |
| `razer.device.misc`                | `getDeviceName`, `getDeviceType`, `getSerial`, `getFirmware`, `getPollRate` / `setPollRate` (`q`), `getDeviceMode` (read-only display)                                                                                              |
| `razer.device.power`               | `getBattery` (`d`), `isCharging` (`b`), `getIdleTime` / `setIdleTime` (`q`)                                                                                                                                                         |
| `razer.device.lighting.brightness` | `getBrightness` / `setBrightness` (`d`, 0–100)                                                                                                                                                                                      |
| `razer.device.lighting.chroma`     | `setNone`, `setSpectrum`, `setWave` (`i`), `setStatic` (`yyy`), `setBreathSingle` (`yyy`)                                                                                                                                           |
| `razer.device.dpi`                 | `getDPI` (`ai`), `setDPI` (`qq`), `maxDPI` (`i`)                                                                                                                                                                                    |
| `razer.device.audio.headset`       | `getEqualizerPreset` / `setEqualizerPreset` (`y`), `getEqualizerBands` / `setEqualizerBands` (`s`), `getSidetone` / `setSidetone` (`y`), `getMicNoiseCancel` / `setMicNoiseCancel` (`y`), `getPowerSaving` / `setPowerSaving` (`y`) |

Equalizer bands are a space-separated string of exactly ten integers in
`-6..=6`, ordered 31 Hz through 16 kHz. Writing bands overwrites the active
preset's curve; the preset buttons restore the factory curves. The driver
rejects idle times of `0xFFFF` seconds or more, so the UI caps the timer at
1092 minutes.

`getDeviceMode` is registered by the daemon on every device but only works when
the driver provides a `device_mode` sysfs attribute. The app reads it once and,
if the call fails (the BlackShark V3 X is one such device), stops calling it and
hides the row instead of reporting an error on every poll. The app never calls
`setDeviceMode`, since switching to device mode (`0:0`) detaches the driver.

## Code layout

| File                  | Purpose                                                                                 |
| --------------------- | --------------------------------------------------------------------------------------- |
| `src/main.rs`         | CLI parsing, shared state/channel setup, tray and window startup, embedded window icon. |
| `src/dbus.rs`         | Blocking OpenRazer client, device discovery, snapshot reads and setters.                |
| `src/capabilities.rs` | Introspection-XML parser mapping interfaces/methods to supported controls.              |
| `src/model.rs`        | Snapshot/command types, shared state, equalizer parsing and validation.                 |
| `src/worker.rs`       | Background poll loop, device selection and command application.                         |
| `src/app.rs`          | `egui` control panel, generic sections gated on capabilities.                           |
| `src/tray.rs`         | `ksni` StatusNotifierItem tray, capability-aware tooltip and menu.                      |
| `src/icon.rs`         | Procedurally drawn circular battery gauge for the tray (no font or image assets).       |
| `src/theme.rs`        | Theme preference, KDE color-scheme parser, live reload, egui visuals and type scale.    |
| `src/notify.rs`       | Bridge that repaints the window and updates the tray handle.                            |
| `scripts/check.sh`    | Canonical format, lint, test and release-build check suite.                              |
| `.githooks/`          | Git hooks, including the pre-commit hook that runs `scripts/check.sh`.                   |
| `.github/workflows/`  | CI: `ci.yml` runs the checks on every push and pull request.                             |

## Development

```sh
cargo fmt
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
```

The canonical check suite is `scripts/check.sh`:

```sh
./scripts/check.sh
```

It runs `cargo fmt --all -- --check`, clippy with `-D warnings`, the tests and
the locked release build. The same script runs in CI on every push and pull
request. To run it automatically before each commit, point Git at the bundled
hooks:

```sh
git config core.hooksPath .githooks
```

The unit tests cover equalizer parsing/validation, capability parsing, D-Bus
introspection and device picking, the tray tooltip/menu data, the icon
renderer, the KDE scheme parser, theme-mode overrides and saved preference,
type scale, duration formatting, idle-time bounds and CLI parsing. They do not
need a device or a running daemon.

## License

MIT
