# Architecture

Skysworth Labs splits responsibilities across an unprivileged user daemon, a minimal root daemon, a CLI, and a Tauri 2 desktop UI.

## Workspace Layout

| Component | Path | Purpose |
|---|---|---|
| `skysworthlabs-common` | `crates/common/` | Versioned JSON-lines IPC protocol (`Command` / `Response`, `RootCommand` / `RootResponse`) |
| `skysworthlabs-hidpp` | `crates/hidpp/` | HID++ 2.0 framing, `hidraw` discovery, DPI, polling rate, lighting, onboard memory backup/restore |
| `skysworthlabs-soundcore` | `crates/soundcore/` | Soundcore Space Q45 (`A3040`) Bluetooth Classic RFCOMM framing and state parser |
| `skysworthlabs-daemon` (`skysworthlabsd`) | `crates/daemon/` | Unprivileged user service owning HID++ devices, Bluetooth headsets, storage jobs, and telemetry |
| `skysworthlabs-rootd` | `crates/rootd/` | Minimal systemd socket-activated root helper for RAPL limits, HP fan control, `nftables` routing, and GPU locks |
| `skysworthlabs-cli` (`skysworthlabs`) | `crates/cli/` | CLI client talking to `skysworthlabsd` |
| `app` | `app/` | Tauri 2 + Svelte 5 + TypeScript desktop UI |

## Privilege & Security Model

- **`skysworthlabsd`** runs as the logged-in user (no root). It accesses Logitech HID++ devices via `uaccess` in `packaging/70-skysworthlabs.rules` and talks to UDisks2 / BlueZ / PowerProfiles over D-Bus.
- **`skysworthlabs-rootd`** runs via systemd socket activation (`/run/skysworthlabs/rootd.sock`). It verifies the caller's `SO_PEERCRED` UID against `/etc/skysworthlabs/rootd.json`, only executes allowlisted actions, saves original power limits so it can restore them on stop/restart/crash, and never makes network requests of its own.
- **IPC Protocol:** One JSON object per newline over Unix domain sockets (`$XDG_RUNTIME_DIR/skysworthlabs.sock`, capped at `MAX_MESSAGE = 64 KiB`, `PROTOCOL_VERSION = 2`).
