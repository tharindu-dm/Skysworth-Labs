# Build from a source archive of this repository:
#   git archive --prefix=skysworthlabs-0.1.2/ -o ~/rpmbuild/SOURCES/skysworthlabs-0.1.2.tar.gz HEAD
#   rpmbuild -bb packaging/rpm/skysworthlabs.spec
%global debug_package %{nil}

Name:           skysworthlabs
Version:        0.1.2
Release:        1%{?dist}
Summary:        Local, zero-telemetry Linux hardware & peripheral orchestration suite
License:        MIT
URL:            https://github.com/tharindu-dm/Skysworth-Labs
Source0:        %{name}-%{version}.tar.gz

Requires:       gtk3 webkit2gtk4.1 nftables udisks2 bluez systemd
Recommends:     power-profiles-daemon fwupd
BuildRequires:  cargo rust nodejs pnpm gcc pkgconfig(gtk+-3.0) pkgconfig(webkit2gtk-4.1) pkgconfig(libudev) pkgconfig(dbus-1)

%description
Zero-telemetry background daemon, lightweight SNI tray, CLI, and Tauri/Svelte desktop UI for
Logitech HID++ peripherals, Bluetooth headsets, storage, and system tuning.

%prep
%autosetup

%build
cargo build --release --locked -p skysworthlabs-daemon -p skysworthlabs-cli -p skysworthlabs-rootd
pnpm --dir app install --frozen-lockfile
pnpm --dir app run tauri build --no-bundle
cargo build --release --locked --manifest-path app/src-tauri/Cargo.toml --bin skysworthlabs-tray

%install
sh packaging/stage.sh %{buildroot}

%post
udevadm control --reload 2>/dev/null || :
gtk-update-icon-cache -qtf /usr/share/icons/hicolor 2>/dev/null || :
echo "Start the device service and tray for your user:"
echo "  systemctl --user enable --now skysworthlabsd.service skysworthlabs-tray.service"
echo "Optional laptop controls: sudo skysworthlabs-root-setup"

# Hands the laptop back while the programs that do it are still installed. An upgrade keeps the service.
%preun
if [ "$1" -eq 0 ] && [ -f /etc/skysworthlabs/rootd.json ]; then
	/usr/bin/skysworthlabs-root-setup --remove ||
		echo "skysworthlabs: could not turn the root service off; reboot if the fans or network stay changed" >&2
fi

%postun
udevadm control --reload 2>/dev/null || :
gtk-update-icon-cache -qtf /usr/share/icons/hicolor 2>/dev/null || :

%files
%license /usr/share/licenses/skysworthlabs/LICENSE
/usr/bin/skysworthlabs
/usr/bin/skysworthlabs-app
/usr/bin/skysworthlabs-root-setup
/usr/bin/skysworthlabs-tray
/usr/bin/skysworthlabsd
/usr/lib/skysworthlabs/skysworthlabs-rootd
/usr/lib/systemd/system/skysworthlabs-rootd.service
/usr/lib/systemd/system/skysworthlabs-rootd.socket
/usr/lib/systemd/user/skysworthlabs-tray.service
/usr/lib/systemd/user/skysworthlabsd.service
/usr/lib/udev/rules.d/70-skysworthlabs.rules
/usr/share/applications/skysworthlabs-app.desktop
/usr/share/icons/hicolor/*/apps/skysworthlabs.png
/usr/share/icons/hicolor/scalable/apps/skysworthlabs.svg
/usr/share/polkit-1/actions/io.skysworthlabs.rootd.policy
