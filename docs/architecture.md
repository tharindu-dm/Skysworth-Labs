# Architecture

Strike Labs splits responsibilities across an unprivileged user daemon, a minimal root daemon, a CLI, and a Tauri 2 desktop UI.

## Workspace Layout

| Component | Path | Purpose |
|---|---|---|
| `strikelabs-common` | `crates/common/` | Versioned JSON-lines IPC protocol (`Command` / `Response`, `RootCommand` / `RootResponse`) |
| `strikelabs-hidpp` | `crates/hidpp/` | HID++ 2.0 framing, `hidraw` discovery, DPI, polling rate, lighting, onboard memory backup/restore |
| `strikelabs-soundcore` | `crates/soundcore/` | Soundcore Space Q45 (`A3040`) Bluetooth Classic RFCOMM framing and state parser |
| `strikelabs-daemon` (`strikelabsd`) | `crates/daemon/` | Unprivileged user service owning HID++ devices, Bluetooth headsets, storage jobs, and telemetry |
| `strikelabs-rootd` | `crates/rootd/` | Minimal systemd socket-activated root helper for RAPL limits, HP fan control, `nftables` routing, and GPU locks |
| `strikelabs-cli` (`strikelabs`) | `crates/cli/` | CLI client talking to `strikelabsd` |
| `app` | `app/` | Tauri 2 + Svelte 5 + TypeScript desktop UI |

## Privilege & Security Model

- **`strikelabsd`** runs as the logged-in user (no root). It accesses Logitech HID++ devices via `uaccess` in `packaging/70-strikelabs.rules` and talks to UDisks2 / BlueZ / PowerProfiles over D-Bus.
- **`strikelabs-rootd`** runs via systemd socket activation (`/run/strikelabs/rootd.sock`). It verifies the caller's `SO_PEERCRED` UID against `/etc/strikelabs/rootd.json`, only executes allowlisted actions, saves original power limits so it can restore them on stop/restart/crash, and never makes network requests of its own.
- **IPC Protocol:** One JSON object per newline over Unix domain sockets (`$XDG_RUNTIME_DIR/strikelabs.sock`, capped at `MAX_MESSAGE = 64 KiB`, `PROTOCOL_VERSION = 2`).
