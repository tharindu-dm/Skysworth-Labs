# Changelog

All notable changes to Skysworth Labs will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Renamed the project from Strike Labs to **Skysworth Labs**: app, command (`skysworthlabs`), services, crates and folders. The install scripts take over an existing Strike Labs install.
- New backup snapshots go to `SkysworthLabs-Backups/`; older `StrikeLabs-Backups/` snapshots are still listed, restored and never pruned.
- Renamed Network Booster to **Network Center**.
- The Storage and Overclock pages now say they are untested.

## [0.1.0] - 2026-11-30

### Added

- **Logitech HID++ 2.0 (`strikelabs-hidpp`):** Device-agnostic `hidraw` discovery, dynamic capability probing (`0x0001`/`0x0005`), DPI and polling rate configuration, onboard profile editing with CRC verification and automatic `original-<unit-id>` backup/restore, zone RGB effects (`0x8070`), and per-key RGB lighting (`0x8080`) with persistent re-application on login/replug.
- **Bluetooth Audio & Soundcore (`strikelabs-soundcore`):** Universal BlueZ + PipeWire/PulseAudio headset telemetry and volume/mute controls, plus Soundcore Space Q45 (`A3040`) RFCOMM state and ambient/ANC mode control.
- **Storage Toolkit (`strikelabs-daemon`):** Block device discovery, SMART health via UDisks2, safe mount/eject (`udisksctl`), incremental folder mirroring with guards against unmounted drives, nested folders, and accidental deletion, and scheduled snapshot backups with restore.
- **Laptop Controls (`strikelabs-rootd`):** `SO_PEERCRED`-verified privileged helper for Intel RAPL power limits (Cool 25 W cap), `power-profiles-daemon` switching, optional `hp-wmi` fan control, per-app `nftables` cgroup v2 network routing and traffic counters, system vitals, and NVIDIA GPU tuning.
- **Desktop App & CLI:** Tauri 2 + Svelte 5 desktop interface with system tray integration, single-instance toggling, optional Omen key shortcut setup, and the `strikelabs` CLI.

### Known limitations

- Storage operations (mirroring, backup, restore, eject) have not been tested on hardware in this release. Keep a separate copy of anything important.
- NVIDIA GPU tuning has not been tested on hardware and writes may fail. The root service also resets GPU clocks, power limit and persistence mode whenever it starts or stops.
- Long copy jobs block the background service until they finish.
