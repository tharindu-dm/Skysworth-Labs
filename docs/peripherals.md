# Peripherals & Bluetooth Audio

## Logitech HID++ 2.0 (Device-Agnostic Discovery)

Skysworth Labs discovers **any** Logitech (`0x046D`) `hidraw` interface whose HID report descriptor declares long HID++ report `0x11` on a vendor usage page (`>= 0xFF00`).

### Device Classification (`crates/hidpp/src/device.rs`)
1. Queries HID++ `0x0005` function `2` (`getDeviceType`):
   - `0` / `2` → `DeviceKind::Keyboard`
   - `3..=5` → `DeviceKind::Mouse`
2. Falls back to inspecting `0x0001` (`FeatureSet`) if `0x0005` fn `2` is unavailable:
   - `0x2201` (Adjustable DPI) → Mouse
   - `0x8080` (Per-key RGB), `0x4522` (Key disable), or `0x40A2` (Fn swap) → Keyboard

### Dynamic Capabilities
Only the features listed in `ALLOWED_FEATURES` (`crates/hidpp/src/device.rs`) may be called, so firmware flashing and factory reset features are blocked. The main ones:
- `0x2201` — Adjustable DPI ranges and active DPI
- `0x8060` — Report / polling rate
- `0x8100` — Onboard memory profile directory, backup, restore, and activation
- `0x8070` — Zone RGB effects (Off, Static, Breathe, Cycle)
- `0x8080` — Per-key RGB lighting (with background watcher reapplying saved lighting on login, replug, and resume)

The UI (`MousePage.svelte` and `KeyboardPage.svelte`) adapts its visible tabs and controls to the capabilities reported by the connected device.

## Bluetooth Headsets (`crates/daemon/src/headset.rs`)

Skysworth Labs uses a two-tier model for Bluetooth audio:

1. **Universal Tier (Any Bluetooth Headset):**
   - Discovers paired and connected BlueZ audio headsets (`Icon: audio-headset` / `audio-headphones` or A2DP/HFP/HSP UUIDs, excluding phones and PCs).
   - Reads battery percentage via BlueZ (`bluetoothctl info`).
   - Reads active PipeWire / PulseAudio sink volume, mute state, Bluetooth codec (`LDAC`, `AAC`, `SBC`, etc.), and profile (`a2dp-sink`, `headset-head-unit`) via `pactl`, and exposes volume/mute controls.
2. **Soundcore Tier (`crates/soundcore`):**
   - When a Soundcore Space Q45 (`A3040`) is connected, Skysworth Labs opens RFCOMM channel 15 to read firmware/serial/EQ/paired-devices state and control Ambient Sound modes (Noise Cancelling, Transparency, Normal).

## Device Descriptors (`registry/devices/*.toml`)

Descriptors map a USB ID or a Bluetooth name to a page in the app. Built-in ones are compiled in (`crates/registry/src/lib.rs`, `BUILTIN_TOMLS`). Add your own without rebuilding by putting a `.toml` file in `$XDG_CONFIG_HOME/skysworthlabs/devices/` (default `~/.config/skysworthlabs/devices/`) and restarting `skysworthlabsd`. A file with the same `id` replaces the built-in one, and an invalid file is skipped with a message in the daemon log.

```toml
[device]
id = "my-mouse"            # unique; reuse a built-in id to override it
name = "My Mouse"
category = "mouse"         # mouse, keyboard, gamepad or headset
protocol = "hidpp20"       # hidpp20, hid_playstation or soundcore_rfcomm
vendor_id = "046d"         # four hex digits (find them with lsusb)
product_ids = ["c094"]
route = "#/mouse"          # page opened from the device list
```

Bluetooth devices use `bt_name_patterns = ["part of the name"]` instead of USB ids. IDs here only pick a page; the features a device offers are still probed from the device itself.
