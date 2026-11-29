/** Turns a 4-byte onboard button assignment into words. */

const MOUSE: Record<number, string> = {
  0x01: "Primary click",
  0x02: "Secondary click",
  0x04: "Middle click",
  0x08: "Back",
  0x10: "Forward",
};

const FUNCTIONS: Record<number, string> = {
  0x00: "Disabled",
  0x01: "Scroll left",
  0x02: "Scroll right",
  0x03: "DPI up",
  0x04: "DPI down",
  0x05: "Cycle DPI",
  0x06: "Default DPI",
  0x07: "DPI shift",
  0x08: "Next profile",
  0x09: "Previous profile",
  0x0a: "Cycle profile",
  0x0b: "G-Shift",
  0x10: "Scroll down",
  0x11: "Scroll up",
};

const MEDIA: Record<number, string> = {
  0xb5: "Next track",
  0xb6: "Previous track",
  0xb7: "Stop",
  0xcd: "Play / pause",
  0xe2: "Mute",
  0xe9: "Volume up",
  0xea: "Volume down",
};

// USB HID keyboard usages.
const NAMED_KEYS: Record<number, string> = {
  0x28: "Enter", 0x29: "Esc", 0x2a: "Backspace", 0x2b: "Tab", 0x2c: "Space",
  0x46: "Print Screen", 0x49: "Insert", 0x4a: "Home", 0x4b: "Page Up", 0x4c: "Delete",
  0x4d: "End", 0x4e: "Page Down", 0x4f: "Right", 0x50: "Left", 0x51: "Down", 0x52: "Up",
};

const MODIFIERS = ["Ctrl", "Shift", "Alt", "Super"];

export function keyName(code: number): string {
  if (code >= 0x04 && code <= 0x1d) return String.fromCharCode(65 + code - 0x04);
  if (code >= 0x1e && code <= 0x27) return String((code - 0x1d) % 10);
  if (code >= 0x3a && code <= 0x45) return `F${code - 0x39}`;
  if (code >= 0x68 && code <= 0x73) return `F${code - 0x68 + 13}`;
  return NAMED_KEYS[code] ?? `Key 0x${code.toString(16)}`;
}

export function describeButton(bytes: number[]): string {
  const [first = 0xff, second = 0xff, third = 0xff, fourth = 0xff] = bytes;
  const raw = () => `Unknown (${bytes.map((b) => b.toString(16).padStart(2, "0")).join("")})`;
  if (bytes.every((b) => b === 0xff)) return "Not assigned";
  const behaviour = first >> 4;
  if (behaviour === 0x0) return "Macro";
  if (behaviour === 0x9) return FUNCTIONS[second] ?? raw();
  if (behaviour !== 0x8) return raw();
  const value = (third << 8) | fourth;
  switch (second) {
    case 0x00:
      return "Disabled";
    case 0x01:
      return MOUSE[value] ?? raw();
    case 0x02: {
      // Left and right variants of a modifier read the same.
      const held = MODIFIERS.filter((_, i) => third & (0x11 << i));
      return [...held, ...(fourth ? [keyName(fourth)] : [])].join(" + ") || "Disabled";
    }
    case 0x03:
      return MEDIA[value] ?? `Media 0x${value.toString(16)}`;
    default:
      return raw();
  }
}
