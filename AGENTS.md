# Skysworth Labs Agent Guide

## Project Overview

Skysworth Labs is a local, zero-telemetry Linux hardware & peripheral hub built as a Rust workspace (`crates/*`) paired with a Tauri 2 + Svelte 5 TypeScript desktop application (`app/`).

- **User daemon (`crates/daemon` / `skysworthlabsd`):** Unprivileged systemd user service owning Logitech HID++ 2.0 devices (`crates/hidpp`), Bluetooth headsets (`crates/soundcore` + BlueZ/PipeWire), external/internal storage jobs (`crates/daemon/src/storage.rs`), system vitals, and gear inventory.
- **Root helper (`crates/rootd` / `skysworthlabs-rootd`):** Socket-activated privileged helper performing allowlisted hardware actions (Intel RAPL limits, optional `hp-wmi` fan control, `nftables` per-app network routing, NVIDIA clock/power locks). Verifies caller UID via `SO_PEERCRED` against `/etc/skysworthlabs/rootd.json`.
- **Shared IPC (`crates/common`):** JSON-lines protocol (`Command` / `Response`, `RootCommand` / `RootResponse`) over Unix domain sockets. Keep `app/src/lib/types.ts` strictly mirrored with `crates/common/src/lib.rs`.
- **CLI (`crates/cli` / `skysworthlabs`):** Terminal interface to `skysworthlabsd` and HID++ backup/restore.
- **UI (`app/`):** Svelte 5 runes + TypeScript frontend bundled via Vite and embedded in Tauri 2 (`app/src-tauri/`). Uses locally bundled `@fontsource/oxanium` for headings/navigation (`--font-display`) to remain 100% offline.

## Core Principles

1. **Device-Agnostic First:** Never hardcode personal USB PIDs, Bluetooth MACs/model names, or laptop names as hard requirements. Probe capabilities dynamically (HID++ `0x0001` feature set & `0x0005` device type, BlueZ audio properties + `pactl`, sysfs + UDisks2, DMI product name) and degrade gracefully when vendor-specific extras are absent.
2. **Keep Logic Clean & Safe:**
   - Do not modify `ALLOWED_FEATURES` in `crates/hidpp/src/device.rs` to permit firmware flashing or factory reset commands.
   - Always guard removable-media writes (`/run/media/`, `/media/`, `/mnt/`) against active mounts in `/proc/mounts` so unplugged drives never write to the root filesystem.
   - Preserve atomic file writes (write temp + `sync_all` + `rename`) for persisted configs and file mirrors.
   - Keep the deletion guards in `crates/daemon/src/storage.rs` (`check_separate`, `check_prunable`, empty source). Test destructive paths only inside temporary folders.
3. **Public Repository Hygiene:**
   - Never commit proprietary vendor binaries, installers, extracted DLLs, or decompiled dumps (`re/`, `reference/`, `*.ko`), or captures holding real serials, unit IDs, or MAC addresses.
   - Keep `packaging/icons/skysworthlabs.svg` and `app/src/lib/mark.svg` using matching `<path d="...">` shapes so `packaging/test-icons.sh` passes.

## Verification Checklist

Run these after code changes:
```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir app check
pnpm --dir app test
pnpm --dir app build
sh packaging/test-icons.sh
```
