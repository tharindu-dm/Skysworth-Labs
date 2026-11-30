# Installation & Setup

Strike Labs is built from source. There are no prebuilt packages yet.

> **Early release (0.1).** Developed and tried on one laptop (HP Victus 15, CachyOS, KDE Plasma). CI builds and tests on Ubuntu 24.04, but the app has not been tried there on real hardware. Other distributions are untested.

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

Install Rust, Node.js and pnpm from their own sites on Debian and Ubuntu. The Node.js package in Ubuntu 24.04 is too old.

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

Quit Solaar, Piper and OpenRGB before using Strike Labs, so two tools do not write to the same device.

## 2. Get the source

```sh
git clone https://github.com/tharindu-dm/StrikeLabs.git
cd StrikeLabs
```

To build a particular release, list the tags with `git tag` and check one out, for example `git checkout v0.1.0`.

Keep this folder. You need it to update and to uninstall.

## 3. Install the app

Run this as your own user, **without** `sudo`:

```sh
./install
```

It builds a release, then installs:

| What | Where |
|---|---|
| `strikelabsd`, `strikelabs`, `strikelabs-app` | `~/.local/bin/` |
| User service, enabled at login | `~/.config/systemd/user/strikelabsd.service` |
| Menu entry and icons | `~/.local/share/applications/`, `~/.local/share/icons/` |

On KDE Plasma it also assigns the Omen key to open or close the window, unless another shortcut already uses that key.

If `strikelabs` is not found in your terminal, add `~/.local/bin` to your `PATH`.

## 4. Install the root helper

This step is needed for the laptop controls, the network booster, GPU tuning, and the udev rule that lets you reach Logitech devices.

Read [`SECURITY.md`](../SECURITY.md) first, and run it only on a source tree you trust. Run it with `sudo` from your own account:

```sh
sudo ./install-root
```

It installs:

| What | Where |
|---|---|
| `strikelabs-rootd` | `/usr/local/lib/strikelabs/` |
| Allowed user ID (yours) | `/etc/strikelabs/rootd.json` |
| Service and socket | `/etc/systemd/system/` |
| udev rule for Logitech `hidraw` devices | `/etc/udev/rules.d/70-strikelabs.rules` |

## 5. Check that it works

```sh
systemctl --user status strikelabsd   # should be active
strikelabs info                       # lists connected Logitech HID++ devices
strikelabs root-status                # answers if the root helper is installed
```

Then open **Strike Labs** from your application menu. Closing the window keeps the app in the system tray.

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

Backups in `~/.local/share/strikelabs/` are kept.

## Troubleshooting

| Problem | What to try |
|---|---|
| A mouse or keyboard is not listed | Run `sudo ./install-root` for the udev rule, replug the device, and quit other tools that control it. |
| Laptop controls are unavailable | Run `strikelabs root-status`. Only the account that ran `sudo ./install-root` may use the helper. |
| Fan or network settings stay changed after uninstalling | Reboot. |
| The Omen key does nothing | Free it in **System Settings > Keyboard > Shortcuts**, then run `./install` again. |

Logs:

```sh
journalctl --user -u strikelabsd -n 50
journalctl -u strikelabs-rootd -n 50
```

Remove serial numbers, MAC addresses and usernames before you paste logs into an issue.
