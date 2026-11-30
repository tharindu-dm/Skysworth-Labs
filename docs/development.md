# Development, Testing & Packaging

## Quick Commands

```sh
./dev                  # Run skysworthlabsd + Tauri dev app (pauses installed user service)
./check                # Run formatting, clippy, Rust tests, frontend typecheck/tests/build, and packaging tests
./install              # Release build + install user binaries, desktop entry, icons, and systemd user service
sudo ./install-root    # Install skysworthlabs-rootd binary, systemd units, and udev rules (packaging/70-skysworthlabs.rules)
./uninstall            # Remove user binaries, desktop entry, and systemd user service
sudo ./uninstall-root  # Remove rootd service and udev rules
```

## Fine-Grained Checks

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir app check
pnpm --dir app test
pnpm --dir app build
sh packaging/test-icons.sh
```

## Icons & Branding

- Source SVGs live in `packaging/icons/skysworthlabs.svg` (512×512 app icon) and `app/src/lib/mark.svg` (sidebar header mark). Both must share the same `<path d="...">` shapes (enforced by `packaging/test-icons.sh`).
- Regenerate PNG icon sizes (`16`–`512` px) and `app/src-tauri/icons/icon.png` with:
  ```sh
  sh packaging/make-icons.sh
  ```

## Licensing

- The application, daemon, CLI, and protocol crates are licensed under the **MIT License** (`LICENSE`).
- The kernel driver patch in `driver/` is licensed under **GPL-2.0-or-later** (`LICENSES/`).
