Name:           skysworthlabs
Version:        0.1.1
Release:        1%{?dist}
Summary:        Local, zero-telemetry Linux hardware & peripheral orchestration suite
License:        MIT
URL:            https://github.com/tharindu-dm/Skysworth-Labs

Requires:       gtk3 webkit2gtk4.1 nftables udisks2 bluez
BuildRequires:  cargo rust nodejs pnpm pkgconfig(gtk+-3.0) pkgconfig(webkit2gtk-4.1) pkgconfig(libudev) pkgconfig(dbus-1)

%description
Zero-telemetry background daemon, lightweight SNI tray, CLI, and Tauri/Svelte desktop UI for
Logitech HID++ peripherals, Bluetooth headsets, DDC/CI displays, gamepads, storage, and system tuning.

%files
%{_bindir}/skysworthlabsd
%{_bindir}/skysworthlabs
%{_bindir}/skysworthlabs-app
%{_bindir}/skysworthlabs-tray
%{_libexecdir}/skysworthlabs/skysworthlabs-rootd
%{_udevrulesdir}/70-skysworthlabs.rules
%{_datadir}/polkit-1/actions/io.skysworthlabs.rootd.policy
%{_datadir}/icons/hicolor/scalable/apps/skysworthlabs.svg
