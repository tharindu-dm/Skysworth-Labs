<p align="center">
  <img src="docs/banner.svg" alt="Skysworth Labs" width="720" />
</p>

<h1 align="center">Skysworth Labs</h1>

<p align="center">
  A local, zero-telemetry Linux hardware &amp; peripheral hub built with Rust, Tauri 2, and Svelte 5.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <a href="LICENSES/GPL-2.0-or-later.txt"><img src="https://img.shields.io/badge/driver%20patch-GPL--2.0--or--later-orange.svg" alt="Driver patch: GPL-2.0-or-later" /></a>
  <img src="https://img.shields.io/badge/platform-Linux-lightgrey.svg" alt="Platform: Linux" />
</p>

---

Skysworth Labs unifies peripheral tuning, Bluetooth audio control, external storage backup/mirroring, and laptop power, fan, GPU, and per-app network controls in a single offline desktop application and CLI — with no accounts, no cloud sync, and no telemetry.

> **Unofficial community project.** Not affiliated with, endorsed by, or sponsored by HP, Logitech, Anker/Soundcore, NVIDIA, or Seagate. All product names and trademarks belong to their respective owners.

> **Early release (0.1).** Developed and tried on one laptop (HP Victus 15, CachyOS, KDE Plasma) with a Logitech G502 Hero, a G512 keyboard and a Soundcore Space Q45. Other hardware is detected by capability but has not been tested. Storage operations and GPU tuning have not been tested on hardware yet. The laptop, GPU and storage features change real hardware and files, so read what a control does before using it.

## Features

- **Logitech HID++ 2.0 Peripherals (`crates/hidpp`)**
  - Device-agnostic `hidraw` discovery (`0x046D`) and dynamic capability probing (`0x0001` / `0x0005`) — no hardcoded device list required.
  - Mouse DPI ranges, polling rate (`0x8060`), onboard memory profiles (`0x8100`) with CRC-16 verification, and automatic `original-<unit-id>` backups before the first write.
  - Zone RGB effects (`0x8070`: Off, Static, Breathe, Cycle) and per-key RGB lighting (`0x8080`) with automatic reapplication on login, wake, and replug.
- **Bluetooth Audio & Soundcore (`crates/soundcore`)**
  - Universal BlueZ + PipeWire/PulseAudio headset battery, codec, profile, volume, and mute controls.
  - Soundcore Space Q45 (`A3040`) RFCOMM protocol support for firmware/EQ/paired-device info and Noise Cancelling / Transparency / Normal switching.
- **Storage Toolkit (`crates/daemon/src/storage.rs`)** — *untested on real drives*
  - Block device discovery and SMART health via sysfs and UDisks2, plus safe mount and USB bridge power-off (`udisksctl`).
  - Incremental folder mirroring. It refuses unmounted drives and nested folders, and with **delete extra files** on, it also refuses an empty source and a target as wide as your home folder.
  - Scheduled snapshot backups (`Manual`, `Hourly`, `Daily`, `Weekly`) and restore.
- **Laptop Controls, Network Center & Telemetry (`crates/rootd`, `crates/daemon`)**
  - **Performance:** `Balanced` / `Performance` switching (`power-profiles-daemon`), Cool mode (25 W Intel RAPL cap with saved-limit restoration), and optional `hp-wmi` Auto/Max fan control.
  - **Network Center:** Per-app Ethernet/Wi-Fi routing, app blocking, and live upload/download byte counters via `nftables` + cgroup v2 (`app.slice`), pausing interface pinning automatically when a VPN is active.
  - **Vitals & Overclock:** CPU, GPU, memory, drive wear/TRIM/SMART metrics, battery health, `sched-ext` & `fwupdmgr` status, and NVIDIA clock and power limit controls via NVML (*GPU tuning is untested on hardware*).
- **Desktop Integration (`app/`)**
  - System tray (`StatusNotifierItem`), single-instance window toggle, and optional Omen key global shortcut setup on KDE Plasma.

> **Note:** Quit Solaar, Piper, and OpenRGB before running Skysworth Labs so two tools do not write to the same HID++ device simultaneously.

## Prerequisites

### Build Dependencies

- **Rust** through [rustup](https://rustup.rs); `rust-toolchain.toml` picks the version
- **Node.js** (22.12+) and **pnpm**
- **Tauri 2 Linux libraries:** WebKitGTK 4.1, GTK 3, `librsvg`, `libayatana-appindicator3`, `libudev`, `dbus`, `openssl`

See [`CONTRIBUTING.md`](CONTRIBUTING.md#prerequisites) for `apt` and `pacman` install commands.

### Runtime Dependencies (Optional per Feature)

- `systemd` (user service for `skysworthlabsd`, socket activation for `skysworthlabs-rootd`)
- `power-profiles-daemon`, `nftables` (`nft`), `udisks2` (`udisksctl`), `bluez` (`bluetoothctl`), `pactl` (PipeWire/PulseAudio), `nvidia-smi`, `fwupdmgr`

## Install and Run

Upgrading from Strike Labs (the earlier name): run both install scripts below. They copy your settings and backups and remove the old programs.

Install the build dependencies above, then:

```sh
git clone https://github.com/tharindu-dm/Skysworth-Labs.git
cd Skysworth-Labs
./install            # release build into ~/.local, enables user service at login
sudo ./install-root  # installs the allowlisted root helper, systemd socket, and udev rules
```

The [installation guide](docs/installation.md) covers prerequisites, verification, updating, and troubleshooting.

Open **Skysworth Labs** from your application menu (or press the **Omen key** on supported KDE Plasma setups to toggle the window; closing the window minimizes to the tray).

To uninstall:

```sh
./uninstall          # removes user binaries, desktop entry, and user service (keeps backups)
sudo ./uninstall-root # restores hardware defaults and removes rootd + udev rules
```

## Command Line

`skysworthlabs` provides a scriptable CLI alongside the desktop app:

```sh
skysworthlabs info                        # show connected HID++ devices and settings (JSON)
skysworthlabs backup [dir]                # back up onboard memory from connected devices
skysworthlabs restore <dir>               # restore a backup matching the connected device
skysworthlabs root-status                 # check skysworthlabs-rootd status via skysworthlabsd
skysworthlabs performance [cool|balanced|performance]
skysworthlabs fan <auto|max>              # hand fans to firmware or run at full speed
skysworthlabs network [on|off]            # show or toggle the per-app Network Center
skysworthlabs vitals                      # CPU, GPU, memory, drive health, top processes (JSON)
skysworthlabs gear                        # USB tree, displays, drives, Bluetooth, input (JSON)
skysworthlabs headset [ambient <anc|transparency|normal>]
skysworthlabs overclock                   # GPU/CPU clocks and power limits (JSON)
skysworthlabs settings                    # battery health, firmware updates, scheduler (JSON)
skysworthlabs storage                     # drives, mirror jobs, and backup snapshots (JSON)
skysworthlabs eject <dev>                 # safely unmount and power off an external drive
```

## Recovery & Backups

Mouse onboard memory backups are stored in `~/.local/share/skysworthlabs/backups/`. Before its first write to any device, `skysworthlabsd` creates `original-<unit-id>/`. To restore:

```sh
skysworthlabs restore ~/.local/share/skysworthlabs/backups/original-<unit-id>
```

## Development & Testing

```sh
./dev      # run skysworthlabsd + Tauri dev window from source (pauses installed user service)
./check    # format, clippy, Rust tests, Svelte check/tests/build, Tauri checks, packaging tests
```

Logs can be inspected with:

```sh
journalctl --user -u skysworthlabsd
journalctl -u skysworthlabs-rootd
```

## Documentation

| Guide | Contents |
|---|---|
| [`docs/README.md`](docs/README.md) | Documentation index |
| [`docs/installation.md`](docs/installation.md) | Prerequisites, install, update, uninstall, and troubleshooting |
| [`docs/architecture.md`](docs/architecture.md) | Workspace crates, privilege separation, and IPC protocol |
| [`docs/peripherals.md`](docs/peripherals.md) | Generic Logitech HID++ 2.0 discovery and Bluetooth/Soundcore audio |
| [`docs/storage-toolkit.md`](docs/storage-toolkit.md) | Drive health, mirroring, and scheduled backups |
| [`docs/laptop-and-rootd.md`](docs/laptop-and-rootd.md) | Power modes, RAPL, `hp-wmi` fans, `nftables` routing, and GPU tuning |
| [`docs/development.md`](docs/development.md) | Build, check, icon regeneration, and packaging scripts |
| [`docs/protocol-notes.md`](docs/protocol-notes.md) | Verified HID++ 2.0 wire layouts |

## Security & Contributing

- **Security:** See [`SECURITY.md`](SECURITY.md) for the privilege boundary and how to report vulnerabilities privately.
- **Contributing:** See [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md).

## License

- The application, daemon, CLI, and protocol crates are licensed under the **[MIT License](LICENSE)**.
- The kernel driver patch in [`driver/`](driver/README.md) is licensed under **[GPL-2.0-or-later](LICENSES/GPL-2.0-or-later.txt)**, matching the file it changes.
