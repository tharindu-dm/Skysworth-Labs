# Skysworth Labs Documentation

Welcome to the Skysworth Labs documentation. Skysworth Labs is a local, zero-telemetry Linux hardware hub for laptops, HID++ peripherals, Bluetooth headsets, and external/internal storage.

## Contents

- [Installation & Setup](installation.md) — Prerequisites, install, verification, updating, uninstalling, and troubleshooting.
- [Architecture](architecture.md) — Rust daemon (`skysworthlabsd`), privileged helper (`skysworthlabs-rootd`), IPC protocol, and Tauri + Svelte frontend.
- [Peripherals & Audio](peripherals.md) — Generic Logitech HID++ 2.0 auto-discovery, onboard memory backups, and universal Bluetooth headset + Soundcore ANC support.
- [Storage Toolkit](storage-toolkit.md) — Drive health, safe eject, folder mirroring, and scheduled backups.
- [Laptop Controls & `rootd`](laptop-and-rootd.md) — Power modes, RAPL limits, optional `hp-wmi` fan control, per-app `nftables` routing, Vitals, and GPU/CPU telemetry.
- [Development & Packaging](development.md) — Building, testing, formatting, systemd services, udev rules, and installation scripts.
- [HID++ Protocol Notes](protocol-notes.md) — HID++ 2.0 wire layouts checked against real devices.
- [Fan driver patch](../driver/README.md) — The optional, experimental `hp-wmi` patch.
