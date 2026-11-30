# Protocol notes (verified on the real devices)

## Transport
- G502 Hero vendor interface: usage page 0xFF00, reports 0x10 and 0x11.
- G512 Carbon vendor interface: usage page 0xFF43, reports 0x11 and 0x12 (no 0x10).
- Skysworth Labs therefore always sends 20-byte report 0x11, device index 0xFF.
- Byte 3 is `function << 4 | software id` (we use 0x0B). Errors reply with feature
  index 0xFF, then the request's feature index, tag and error code.

## 0x8100 onboard profiles (G502 Hero, profile format 2)
- 16 writable sectors, 5 factory (ROM) profiles at 0x0101+, 11 buttons, G-Shift present.
- Sector size 256; the last two bytes are CRC-16/CCITT-FALSE, big-endian.
- Sectors 0-5 had valid CRCs. Unused sectors 6-15 and the ROM sectors did not.
- Function 5 reads 16 bytes at (sector, offset); reads must stay inside the sector.
- Sector 0 is the directory: `sector u16, enabled u8, pad` until 0xFFFF.
- Profile: [0] report interval ms, [1] default DPI index, [2] shift DPI index,
  [3..13] five little-endian DPI values (0 = unused), [32..] 4 bytes per button,
  [96..] G-Shift buttons, [160..208] name, [208..252] four 11-byte lighting blocks.

## Source
Layouts were read from Solaar's `logitech_receiver` and confirmed against both devices.
`crates/hidpp/tests/fixtures/` holds the captured sectors and traffic.

## Writing (verified on the real mouse)
Function 6 starts (sector, offset 0, length), function 7 sends 16-byte chunks, function 8 ends.
Skysworth Labs refuses data with a bad size or CRC, skips identical data, and reads back to compare.
Function 1 sets onboard (1) or host (2) mode; function 3 selects the active profile.

## Lighting
- Effect block (11 bytes): effect ID, then ten parameters. IDs: 0 off, 1 static, 3 cycle,
  0x0A breathe. Colour at 1..4; breathe period 4..6, brightness 7; cycle period 6..8, brightness 8.
- Profile sector: zone blocks at 208 (primary) and 219 (logo).
- 0x8070 live effect (G512): function 1 zone info (count at byte 3), function 2 effect info
  (ID at bytes 2..4), function 3 `zone, effect index, ten parameters, storage=0`.
- 0x8080 per-key (G512): function 3 in a 64-byte report: `0, 0x01, 0, count, (HID usage, r, g, b)`
  up to 14 keys, then function 5 commits. The keyboard acknowledges both. Source: g810-led.
- Keyboard lighting is volatile. The service stores it in `~/.config/skysworthlabs/keyboard.json`.
- Fn on the G512 has the right-Super light address, 0xE7.
- Live mouse lighting: 0x8070 function 8 `1` takes control and `0` releases it; reselecting
  the active profile then reloads its stored lighting. Both devices accept live changes.
