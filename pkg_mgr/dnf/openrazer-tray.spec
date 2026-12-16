%global repo OpenRazerTray

Name:           openrazer-tray
Version:        0.1.0
Release:        1%{?dist}
Summary:        Tray control panel for devices managed by the OpenRazer daemon
License:        MIT
URL:            https://github.com/dstudios-735453/OpenRazerTray
Source0:        %{url}/archive/refs/tags/v%{version}.tar.gz#/%{name}-%{version}.tar.gz

BuildRequires:  cargo
BuildRequires:  rust >= 1.95
BuildRequires:  pkgconf-pkg-config
BuildRequires:  dbus-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  wayland-devel
BuildRequires:  libX11-devel
BuildRequires:  libXcursor-devel
BuildRequires:  libXrandr-devel
BuildRequires:  libXi-devel
BuildRequires:  mesa-libGL-devel
Recommends:     openrazer-daemon

%description
A native tray icon and control panel for devices managed by the OpenRazer
daemon on Linux. Device capabilities are discovered over D-Bus and only the
controls supported by the selected device are shown.

%prep
%autosetup -n %{repo}-%{version}

%build
cargo build --release --locked

%install
install -Dpm0755 target/release/openrazer-tray %{buildroot}%{_bindir}/openrazer-tray
install -Dpm0644 assets/openrazer-tray.desktop %{buildroot}%{_datadir}/applications/openrazer-tray.desktop
install -Dpm0644 assets/openrazer-tray.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/openrazer-tray.svg

%files
%license LICENSE
%doc README.md
%{_bindir}/openrazer-tray
%{_datadir}/applications/openrazer-tray.desktop
%{_datadir}/icons/hicolor/scalable/apps/openrazer-tray.svg

%changelog
* Wed Dec 16 2026 dstudios-735453 <dstudios-735453@users.noreply.github.com> - 0.1.0-1
- Initial package
