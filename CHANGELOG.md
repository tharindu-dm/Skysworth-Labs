# Changelog

All notable changes to Skysworth Labs will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Backup jobs can keep only the newest 5, 10 or 30 snapshots; new jobs keep 10. Existing jobs still keep every snapshot.
- The Arch package now installs the user and root service units, a menu entry and all icon sizes, and ships `skysworthlabs-root-setup` to turn the root service on for your user.
- A `.deb` builder (`packaging/deb/build.sh`), a complete rpm spec and a tag-triggered workflow that builds the packages and a tarball with checksums. The deb and rpm have not yet been built on Debian or Fedora.

### Fixed

- **A folder mirror asks before its first run deletes or replaces files that are already in the target.** It also asks before it removes more than half of a mirror, if that is more than 10 files.
- **Restoring a backup no longer overwrites your current files with one click.** It goes to a new folder; restoring in place asks first and keeps every file it replaces.
- Mirrors, backups and restores keep file and folder permissions. On Btrfs and XFS a private file could become readable to other users of the computer, and scripts stopped being executable.
- Mirrors, backups and restores no longer follow links inside the target, which could lead writes outside the folder you chose.
- One unreadable file no longer stops a whole mirror or backup. It is left out and named in the job's status, and a mirror keeps the copy it has.
- A scheduled mirror or backup that keeps failing waits longer each time, from 10 minutes up to 6 hours, instead of running again every 30 seconds and wearing the drive.
- A backup that does not fit on the drive is not started, and snapshots cut off by a crash or a lost drive are cleared before the next one.
- Fan control uses the names and values of the real kernel drivers. ASUS laptops are now recognised, Dell laptops are no longer offered a Max setting their driver refuses, and desktop boards show fan speeds without fan buttons that could not work. Only HP has been tested on hardware.
- Cool never raises a power limit. On a processor at or below 25 W it used to allow more power, and such laptops always showed as Cool; it is now unavailable there and says why.
- GPU tuning reads each setting back and puts everything back if one fails, instead of stopping half-way. Values out of range are refused instead of quietly changed.
- Resetting the GPU reports what failed, and returns to the settings from before the first change instead of switching other programs' settings off.
- Starting or stopping the root service no longer resets fans that another program set, and trouble with the fans no longer skips restoring the GPU.
- A damaged note of the earlier network settings no longer keeps the root service from cleaning up and starting until the next reboot.
- Damaged settings files are kept as `.bad-…` beside the original instead of being replaced by the next change, and Network Center says when its choices were lost.
- Lighting returns after a keyboard is plugged in again even if watching for devices failed once, or the system took a moment to give access to the keyboard.
- A long backup no longer holds up the check that keeps power limits and network choices in place, and stopping the service lets a write to the mouse finish.
- The root service refuses callers it does not know without reading their request, and answers a limited number of connections at a time.
- Network Center also pauses link choices for a VPN that carries only IPv6, and while the system cannot tell whether there is one.
- Both services run in a much tighter systemd sandbox. Neither can open an internet connection, and the root service sees no device except the NVIDIA card.
- Root service errors name the right fix for both installs (`skysworthlabs-root-setup` for a package, `./install-root` from source), and the "service is not running" errors in the app and CLI say how to start it.
- Device descriptors in `~/.config/skysworthlabs/devices/` are now read by the daemon, and descriptors with malformed USB ids are skipped.
- The root service no longer panics on a GPU whose reported tuning limits are inverted or outside the safety range.

## [0.1.2] - 2026-12-04

### Changed

- Release builds strip debug symbols, which makes the binaries about 30% smaller.

### Fixed

- `./install` names missing build tools instead of stopping at `cargo: not found`, and finds a rustup `cargo` that is not on `PATH` yet.
- Corrected the repository address in the clone commands and package metadata.
- Network Center finds `nft` and `ip` in `/usr/sbin` as well as `/usr/bin`.

### Removed

- The udev rules that gave you access to Sony controllers (`hidraw`) and to graphics-card I2C buses, which nothing in Skysworth Labs used. Run `sudo ./install-root` to update the installed rule; access already given lasts until you reboot. Tools such as `ddcutil` that relied on the I2C rule need their own.

## [0.1.1] - 2026-12-01

### Added

- **Logitech HID++ 2.0 (`skysworthlabs-hidpp`):** Device-agnostic `hidraw` discovery, dynamic capability probing (`0x0001`/`0x0005`), DPI and polling rate configuration, onboard profile editing with CRC verification and automatic `original-<unit-id>` backup/restore, wireless receiver index (`1..=6`) & battery (`0x1000`/`0x1004`) support, zone RGB effects (`0x8070`), and per-key RGB lighting (`0x8080`) with event-driven re-application on login, replug, and sleep wake.
- **Bluetooth Audio & Soundcore (`skysworthlabs-soundcore`):** Universal BlueZ (`zbus`) + PipeWire/PulseAudio headset telemetry and volume/mute controls, plus Soundcore Space Q45 (`A3040`) RFCOMM state and ambient/ANC mode control.
- **Display & Gamepad Modules (`skysworthlabs-display`, `skysworthlabs-gamepad`):** Library code for DDC/CI monitor control and DualSense telemetry. No program uses it yet, so the app has neither feature.
- **Declarative Device Registry (`skysworthlabs-registry`):** Built-in TOML device descriptors with `$XDG_CONFIG_HOME/skysworthlabs/devices/*.toml` user overrides.
- **Storage Toolkit (`skysworthlabs-daemon`):** Block device discovery, SMART health via UDisks2 D-Bus (`zbus`), safe mount/eject, `FICLONE` reflink + `copy_file_range` incremental folder mirroring with mount and deletion safety guards, and scheduled snapshot backups with restore (`SkysworthLabs-Backups/` and legacy `StrikeLabs-Backups/`).
- **System Controls & Root Helper (`skysworthlabs-rootd`):** `SO_PEERCRED`-verified privileged helper for Intel/AMD RAPL power limits (Cool 25 W cap), `power-profiles-daemon` (`Balanced`, `Performance`, `Powersave`), optional multi-vendor fan control, per-app `nftables` cgroup v2 Network Center, persistent NVML + AMD/Intel sysfs GPU telemetry, and tracked NVIDIA GPU tuning (`/run/skysworthlabs/gpu.json`).
- **Desktop App, Detached Tray & CLI:** Tauri 2 + Svelte 5 responsive desktop interface with automatic Desktop PC vs. Laptop detection, `°C`/`°F` temperature toggle, two-tab My Gear view, lightweight detached `skysworthlabs-tray` (`ksni`), optional Omen key shortcut on KDE Plasma, multi-distro packaging specs (`PKGBUILD`, `.deb`, `.rpm`, Polkit), and the `skysworthlabs` CLI.

### Changed

- Renamed the project from Strike Labs to **Skysworth Labs** (`skysworthlabs*`) with automatic migration from earlier installs (`migrate.sh`, `install-root`).
- Migrated `skysworthlabsd` to an async `tokio` runtime with per-subsystem locks and `NETLINK_KOBJECT_UEVENT` + `logind` event-driven hotplug/resume, replacing `nvidia-smi`, `busctl`, `bluetoothctl`, `powerprofilesctl`, `udisksctl`, and `fwupdmgr` polling subprocesses.

### Known limitations

- Storage operations (mirroring, backup, restore, eject) and NVIDIA GPU tuning have not been verified on hardware in this pre-release. Keep a separate copy of important files.

## [0.1.0] - 2026-11-30

- Initial public pre-release of Strike Labs.
