# Contributing to Skysworth Labs

Thank you for your interest in contributing to Skysworth Labs! Whether you are fixing a bug, adding support for new peripherals or laptops, improving the UI, or updating documentation, contributions are very welcome.

## Getting Started

### Prerequisites

- **Rust** through [rustup](https://rustup.rs); `rust-toolchain.toml` pins the version used by CI
- **Node.js** (22.12+) and **pnpm**
- **Tauri 2 Linux build dependencies** (WebKitGTK 4.1, GTK 3, `librsvg`, `libudev`, `dbus`, `openssl` dev packages)
- **Optional test tools**: `imagemagick` (`identify` for `packaging/test-icons.sh`), `nftables` (`nft` for `crates/rootd/tests/netns.sh`)

On Debian/Ubuntu:

```sh
sudo apt-get install -y build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libudev-dev libdbus-1-dev libssl-dev \
  imagemagick nftables
```

On Arch Linux:

```sh
sudo pacman -S base-devel webkit2gtk-4.1 gtk3 libayatana-appindicator librsvg \
  systemd-libs dbus openssl imagemagick nftables
```

### Running from Source

```sh
./dev
```

This builds `skysworthlabsd`, pauses any installed user service, starts the local daemon, and opens the Tauri development window.

## Before You Open a Pull Request

Run the full verification suite:

```sh
./check
```

Make sure `app/node_modules` is installed (`pnpm --dir app install --frozen-lockfile`) so `./check` also runs Svelte type-checking, Vitest unit tests, Vite build, and the Tauri crate checks (`cargo fmt`, `clippy`, `cargo test`).

## Project Guidelines

1. **Device-Agnostic First:** Never hardcode personal USB PIDs, Bluetooth MAC addresses, serial numbers, or specific laptop models as hard requirements. Probe device capabilities dynamically and degrade gracefully when optional hardware features are absent.
2. **Keep IPC Types Synchronized:** `crates/common/src/lib.rs` and `app/src/lib/types.ts` define the daemon-to-UI JSON protocol and must stay strictly aligned.
3. **Preserve Safety Boundaries:**
   - Do not modify `ALLOWED_FEATURES` in `crates/hidpp/src/device.rs` to allow firmware flashing or factory reset commands.
   - Always validate removable-media paths (`/run/media/`, `/media/`, `/mnt/`) against `/proc/mounts` before writing.
   - Use atomic file writes (temp file + `sync_all` + `rename`) for persisted configuration files and mirrors.
   - Keep `skysworthlabs-rootd` actions strictly allowlisted and reversible.
4. **Artwork Sync:** `packaging/icons/skysworthlabs.svg` and `app/src/lib/mark.svg` must keep matching `<path d="...">` shapes (enforced by `packaging/test-icons.sh`). If you update the icon, regenerate PNGs with `sh packaging/make-icons.sh`.
5. **Public Repository Hygiene:** Never commit proprietary vendor binaries, installers, extracted DLLs, personal device captures, or build outputs. When sharing HID++ or Bluetooth packet captures in issues or PRs, redact serial numbers, unit IDs, and MAC addresses.

## Documentation

See [`docs/README.md`](docs/README.md) for architecture notes, protocol layouts, and subsystem documentation.
