# Packaging manifests

Packaging manifests for `openrazer-tray` live here, one directory per package
manager. All of them package version `0.1.0` from the
`https://github.com/dstudios-735453/OpenRazer-tray` repository at the
`v0.1.0` tag. When releasing a new version, bump the version and source tag in
each manifest and update the checksums where the format uses them.

The shared desktop entry (`assets/openrazer-tray.desktop`) and icon
(`assets/openrazer-tray.svg`) are installed by every package. The app is a
tray/control-panel program, so it recommends/optionally depends on
`openrazer-daemon` instead of starting it.

The Snap icon (`pkg_mgr/snap/icon.svg`) is the same artwork and is also the
source of the embedded window icon (`assets/openrazer-tray.png`). If the icon
changes, update both SVGs and regenerate the PNG with:

```sh
rsvg-convert -w 512 -h 512 pkg_mgr/snap/icon.svg -o assets/openrazer-tray.png
```

## Arch Linux — `pkg_mgr/arch/PKGBUILD`

Build in `pkg_mgr/arch`:

```sh
# After the v0.1.0 release tag exists and the source archive is reachable:
updpkgsums
makepkg -si
```

The checksum is `SKIP` in the repository because it can only be filled in once
the release tarball exists; run `updpkgsums` before building. Crates are
prefetched into `$srcdir/cargo` in `prepare()` and `build()` runs
`cargo build --release --frozen --target "$CARCH-unknown-linux-gnu"`, so the
build step itself needs no network access.

## Void Linux — `pkg_mgr/void/template`

Copy the template into an `xbps-src` tree and build as usual:

```sh
mkdir -p void-packages/srcpkgs/openrazer-tray
cp pkg_mgr/void/template void-packages/srcpkgs/openrazer-tray/template
cd void-packages
./xbps-src pkg openrazer-tray
```

Replace `checksum=SKIP` with the real checksum (for example with `xgensum -i`)
once the release tag exists.

## Snap — `pkg_mgr/snap/snapcraft.yaml`

From `pkg_mgr/snap`:

```sh
snapcraft pack
sudo snap install --dangerous openrazer-tray_0.1.0_amd64.snap
# Optional: let the snap read the host KDE color scheme.
sudo snap connect openrazer-tray:kdeglobals
# Optional: let the in-app Settings checkbox manage host autostart.
sudo snap connect openrazer-tray:autostart
```

The snap builds its own pinned Rust 1.100 toolchain inside the build part so it
does not depend on the older `rustc` in `core24`. The session-bus `org.razer`
name is exposed through the `openrazer` D-Bus plug. Because strict snaps set
`HOME` to the snap's private data directory, the app reads the host KDE scheme
from `$SNAP_REAL_HOME/.config/kdeglobals`, which the `kdeglobals` personal-files
plug exposes after connecting it. The **Start automatically at login** setting
writes `$SNAP_REAL_HOME/.config/autostart/openrazer-tray.desktop` with an
`snap run openrazer-tray --hidden` command, which likewise needs the connected
`autostart` personal-files plug.

Snapcraft must run on Ubuntu 24.04 (or in a matching 24.04 container) because
the manifest targets the `core24` base. The app uses `extensions: [gpu]`, which
wires up the `gpu-2404` plug, the `gpu-2404-wrapper` command-chain and layouts
for `/usr/share/libdrm`, `/usr/share/drirc.d` and `/usr/share/X11/XErrorDB`.
At runtime the connected `mesa-2404` content snap provides the GL/EGL libraries
and the X11/Wayland client libraries; the extension's cleanup step removes
those duplicates from the snap's own prime directory, so the packed `.snap`
intentionally does not contain `libX11`, `libwayland-client`, `libxcb`,
`libXau`, `libXdmcp`, `libXfixes` or `libXext`. `snap pack` linter warnings
about those libraries being missing from the snap are expected with the GPU
extension; the `gpu-2404` content interface must remain connected.

`libxkbcommon` looks for keymaps under `/usr/share/X11/xkb`, which `core24`
does not provide, so the snap stages Ubuntu's `xkb-data` and sets
`XKB_CONFIG_ROOT` to `$SNAP/usr/share/X11/xkb`.

If the manifest changes, remove `parts/`, `stage/` and `prime/` before
rebuilding so Snapcraft does not reuse stale incremental state. The local snap
was checked with `snap pack --check-skeleton` on its unpacked contents and
validated by installing it with `snap install --dangerous` on `core24` with
`mesa-2404` connected; `openrazer-tray --version`, `--help` and normal launch
through `gpu-2404-wrapper` start successfully.

## Flatpak — `pkg_mgr/flatpak/org.dStudios.openrazer-tray.yaml`

```sh
flatpak-builder --user --install --force-clean build-dir \
  pkg_mgr/flatpak/org.dStudios.openrazer-tray.yaml
flatpak run org.dStudios.OpenRazerTray
```

The manifest grants the `x11` socket unconditionally (rather than
`fallback-x11`) because the app intentionally runs through XWayland on Wayland
sessions so it can hide to the tray; requesting both lets Flatpak drop X11
access on Wayland sessions. The manifest builds with a pinned official Rust
1.100.0 toolchain module because the Freedesktop SDK's `rust-stable` extension
is older than the app's MSRV; the toolchain is cleaned out of the final app.
The toolchain sources include checksums for `x86_64` and `aarch64`; update
their URLs and checksums when raising `rust-version` in `Cargo.toml`. The
manifest grants read access to `~/.config/kdeglobals` for live theming and
write access to `~/.config/autostart` for the in-app autostart setting, and
allows talking to the OpenRazer daemon and the StatusNotifierItem tray watcher.
`cargo-sources.json`
is generated from `Cargo.lock` with
[`flatpak-cargo-generator.py`](https://github.com/flatpak/flatpak-builder-tools/tree/master/cargo)
so the Cargo build works without network access; regenerate it whenever
`Cargo.lock` changes:

```sh
python3 flatpak-cargo-generator.py Cargo.lock -o pkg_mgr/flatpak/cargo-sources.json
```

## Fedora / DNF — `pkg_mgr/dnf/openrazer-tray.spec`

Fetch the source archive (for example with `spectool -g -R
pkg_mgr/dnf/openrazer-tray.spec`) and build:

```sh
rpmbuild -ba pkg_mgr/dnf/openrazer-tray.spec
```

The spec uses `cargo build` directly. For a distribution build without network
access, vendor the crates in `Cargo.lock` (for example with `cargo vendor` or
the distribution's Rust packaging macros) and point `%build` at the vendored
source.

## Debian / apt — `pkg_mgr/apt/debian/`

The Debian packaging files are kept in `pkg_mgr/apt/debian/`. To build a binary
package from the checkout, expose that directory as `debian/` at the source
root and run `dpkg-buildpackage`:

```sh
ln -s pkg_mgr/apt/debian debian
dpkg-buildpackage -b -us -uc
rm debian
```

The rules file builds with `cargo build --release --locked` and installs the
binary plus desktop entry and icon. For a source-package build against an
upstream tarball, note that the GitHub archive's top-level directory is named
`OpenRazer-tray-<version>`; repack it as `openrazer-tray-<version>` or
adjust the orig tarball accordingly. As with the RPM spec, archive builds need
Cargo dependencies vendored for offline builds.
