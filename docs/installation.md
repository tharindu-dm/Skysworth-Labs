# Installation & Setup

Skysworth Labs is built from source. There are no prebuilt packages yet.

> **Early release (0.1).** Developed and tried on one laptop (HP Victus 15, CachyOS, KDE Plasma). CI builds and tests on Ubuntu 24.04, but the app has not been tried there on real hardware. Other distributions are untested.

## Upgrading from Strike Labs

The project was renamed from Strike Labs to Skysworth Labs. Run `./install`, then `sudo ./install-root`.

- `./install` copies your settings and mouse backups to the `skysworthlabs` folders and removes the old programs. The old data stays where it was.
- `sudo ./install-root` has the old root service restore hardware defaults, then removes it. Until you run it, laptop controls are unavailable.
- The command is now `skysworthlabs`.

## 1. Install the prerequisites

You need Linux with systemd, [Rust through rustup](https://rustup.rs), Node.js 22.12 or newer, [pnpm](https://pnpm.io/installation), and the Tauri 2 libraries.

Arch Linux and derivatives:

```sh
sudo pacman -S --needed base-devel git rustup nodejs pnpm webkit2gtk-4.1 gtk3 \
  libayatana-appindicator librsvg systemd-libs dbus openssl
```

Debian and Ubuntu:

```sh
sudo apt-get install -y build-essential pkg-config git libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libudev-dev libdbus-1-dev libssl-dev
```

Install Rust, Node.js and pnpm from their own sites on Debian and Ubuntu. The Node.js and Rust packages in Ubuntu 22.04 and 24.04 apt repositories are too old.

On GNOME desktops (such as Ubuntu Desktop or Fedora Workstation), install and enable the AppIndicator / KStatusNotifierItem extension (e.g. `gnome-shell-extension-appindicator`) if you want a system tray icon; otherwise closing the window exits cleanly instead of minimizing to a hidden tray.

`./install` does not install these for you. It stops and names any of `cargo`, `node`, `pnpm`, `cc` or `pkg-config` it cannot find. After installing Rust through rustup, open a new terminal so the new commands are found.

### Optional runtime tools

Each one enables a feature. Without it, that feature is unavailable.

| Tool | Used for |
|---|---|
| `power-profiles-daemon` | Balanced / Performance switching |
| `nftables` (`nft`) | Per-app network routing, blocking and byte counters |
| `udisks2` (`udisksctl`) | Drive health, mounting and safe eject |
| `bluez` (`bluetoothctl`) | Bluetooth headsets |
| `pactl` (PipeWire or PulseAudio) | Headset volume, mute, codec and profile |
| `nvidia-smi` and the NVIDIA driver | GPU telemetry and tuning |
| `fwupdmgr` | Firmware update checks |

Quit Solaar, Piper and OpenRGB before using Skysworth Labs, so two tools do not write to the same device.

## 2. Get the source

```sh
git clone https://github.com/tharindu-dm/Skysworth-Labs.git
cd Skysworth-Labs
```

To build a particular release, list the tags with `git tag` and check one out, for example `git checkout v0.1.0`.

If you downloaded a release's source archive (zip or tar.gz) instead, extract it, open a terminal in the extracted folder and continue below.

Keep this folder. You need it to update and to uninstall.

## 3. Install the app

Run this as your own user, **without** `sudo`:

```sh
./install
```

It builds a release, then installs:

| What | Where |
|---|---|
| `skysworthlabsd`, `skysworthlabs`, `skysworthlabs-app` | `~/.local/bin/` |
| User service, enabled at login | `~/.config/systemd/user/skysworthlabsd.service` |
| Menu entry and icons | `~/.local/share/applications/`, `~/.local/share/icons/` |

On KDE Plasma it also assigns the Omen key to open or close the window, unless another shortcut already uses that key.

If `skysworthlabs` is not found in your terminal, add `~/.local/bin` to your `PATH`.

## 4. Install the root helper

This step is needed for the laptop controls, Network Center, GPU tuning, and the udev rule that lets you reach Logitech devices.

Read [`SECURITY.md`](../SECURITY.md) first, and run it only on a source tree you trust. Run it with `sudo` from your own account:

```sh
sudo ./install-root
```

It installs:

| What | Where |
|---|---|
| `skysworthlabs-rootd` | `/usr/local/lib/skysworthlabs/` |
| Allowed user ID (yours) | `/etc/skysworthlabs/rootd.json` |
| Service and socket | `/etc/systemd/system/` |
| udev rule for Logitech `hidraw` devices | `/etc/udev/rules.d/70-skysworthlabs.rules` |

## Installing from a package

`packaging/arch/PKGBUILD` builds the project from this checkout and installs it under `/usr`:

```sh
cd packaging/arch && makepkg -si
systemctl --user enable --now skysworthlabsd.service skysworthlabs-tray.service
```

If you installed from source before, remove that copy first with `./uninstall` and `sudo ./uninstall-root`, because its unit files take priority over the package's.

The root service (power, fans, GPU, network routing) is off after install, because a package can't know which user to serve. Turn it on from your own account with `sudo skysworthlabs-root-setup`, and off again with `sudo skysworthlabs-root-setup --remove`. Removing the package turns it off for you. `packaging/deb/build.sh` builds a `.deb` and `packaging/rpm/skysworthlabs.spec` an `.rpm` the same way (build steps are in the files). They are untested on real Debian and Fedora systems so far. Package files come from `packaging/stage.sh`, so every package format ships the same list (`packaging/manifest.txt`).

Flatpak and AppImage are not offered. The root service needs `nftables`, hardware files and a system socket, which a sandbox blocks, and an AppImage cannot install a system service. The tag-triggered `Release build` workflow keeps the `.deb`, `.rpm`, a tarball and checksums as workflow artifacts without publishing them.

## 5. Check that it works

```sh
systemctl --user status skysworthlabsd   # should be active
skysworthlabs info                       # lists connected Logitech HID++ devices
skysworthlabs root-status                # answers if the root helper is installed
```

Then open **Skysworth Labs** from your application menu. Closing the window keeps the app in the system tray.

## Update

```sh
git pull
./install
sudo ./install-root
```

If you checked out a release tag, run `git fetch --tags` and check out the newer tag in place of `git pull`.

## Uninstall

```sh
sudo ./uninstall-root   # restores hardware defaults, removes the root helper and udev rule
./uninstall             # removes the app and user service
```

Backups in `~/.local/share/skysworthlabs/` are kept.

## Troubleshooting

| Problem | What to try |
|---|---|
| `cargo: not found`, or `./install` lists missing tools | Install the [prerequisites](#1-install-the-prerequisites), open a new terminal and run `./install` again. |
| A mouse or keyboard is not listed | Run `sudo ./install-root` for the udev rule, replug the device, and quit other tools that control it. |
| Blank or crashing window on NVIDIA + Wayland | Skysworth Labs sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` automatically; if needed, export it manually before starting `skysworthlabs-app`. |
| Laptop controls are unavailable | Run `skysworthlabs root-status`. Only the account that ran `sudo ./install-root` may use the helper. |
| Fan or network settings stay changed after uninstalling | Reboot. |
| The Omen key does nothing | Free it in **System Settings > Keyboard > Shortcuts**, then run `./install` again. |

Logs:

```sh
journalctl --user -u skysworthlabsd -n 50
journalctl -u skysworthlabs-rootd -n 50
```

Remove serial numbers, MAC addresses and usernames before you paste logs into an issue.
