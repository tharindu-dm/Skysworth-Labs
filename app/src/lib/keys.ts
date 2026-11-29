/** A full-size US layout. Widths are in key units; codes are USB HID usages. */
import type { Rgb } from "./types";

export interface Key {
  label: string;
  /** Light address: the USB HID usage, except Fn, which uses right Super's. */
  code: number;
  x: number;
  y: number;
  width: number;
}

type Spec = [label: string, code: number, width?: number, gap?: number];

const run = (labels: string[], codes: number[]): Spec[] => labels.map((l, i) => [l, codes[i]]);
const span = (from: number, count: number) => Array.from({ length: count }, (_, i) => from + i);

function row(y: number, x: number, specs: Spec[]): Key[] {
  return specs.map(([label, code, width = 1, gap = 0]) => {
    x += gap;
    const key = { label, code, x, y, width };
    x += width;
    return key;
  });
}

export const KEYS: Key[] = [
  ...row(0, 0, [["Esc", 0x29], ["F1", 0x3a, 1, 1], ...run(["F2", "F3", "F4"], span(0x3b, 3)),
    ["F5", 0x3e, 1, 0.5], ...run(["F6", "F7", "F8"], span(0x3f, 3)),
    ["F9", 0x42, 1, 0.5], ...run(["F10", "F11", "F12"], span(0x43, 3))]),
  ...row(1.3, 0, [["`", 0x35], ...run([..."1234567890"], span(0x1e, 10)), ["-", 0x2d], ["=", 0x2e],
    ["Back", 0x2a, 2]]),
  ...row(2.3, 0, [["Tab", 0x2b, 1.5],
    ...run([..."QWERTYUIOP"], [0x14, 0x1a, 0x08, 0x15, 0x17, 0x1c, 0x18, 0x0c, 0x12, 0x13]),
    ["[", 0x2f], ["]", 0x30], ["\\", 0x31, 1.5]]),
  ...row(3.3, 0, [["Caps", 0x39, 1.75],
    ...run([..."ASDFGHJKL"], [0x04, 0x16, 0x07, 0x09, 0x0a, 0x0b, 0x0d, 0x0e, 0x0f]),
    [";", 0x33], ["'", 0x34], ["Enter", 0x28, 2.25]]),
  ...row(4.3, 0, [["Shift", 0xe1, 2.25],
    ...run([..."ZXCVBNM,./"], [0x1d, 0x1b, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38]),
    ["Shift", 0xe5, 2.75]]),
  ...row(5.3, 0, [["Ctrl", 0xe0, 1.25], ["Super", 0xe3, 1.25], ["Alt", 0xe2, 1.25], ["", 0x2c, 6.25],
    ["Alt", 0xe6, 1.25], ["Fn", 0xe7, 1.25], ["Menu", 0x65, 1.25], ["Ctrl", 0xe4, 1.25]]),
  ...row(0, 15.25, run(["Prt", "Scr", "Pse"], span(0x46, 3))),
  ...row(1.3, 15.25, run(["Ins", "Hm", "PgU"], span(0x49, 3))),
  ...row(2.3, 15.25, run(["Del", "End", "PgD"], span(0x4c, 3))),
  ...row(4.3, 16.25, [["↑", 0x52]]),
  ...row(5.3, 15.25, run(["←", "↓", "→"], [0x50, 0x51, 0x4f])),
  ...row(1.3, 18.5, run(["Num", "/", "*", "-"], span(0x53, 4))),
  ...row(2.3, 18.5, run(["7", "8", "9", "+"], [0x5f, 0x60, 0x61, 0x57])),
  ...row(3.3, 18.5, run(["4", "5", "6"], span(0x5c, 3))),
  ...row(4.3, 18.5, run(["1", "2", "3", "↵"], [0x59, 0x5a, 0x5b, 0x58])),
  ...row(5.3, 18.5, [["0", 0x62, 2], [".", 0x63]]),
];

const ALL = KEYS.map((k) => k.code);

export const GROUPS: Record<string, number[]> = {
  All: ALL,
  WASD: [0x1a, 0x04, 0x16, 0x07],
  Arrows: [0x52, 0x50, 0x51, 0x4f],
  "F keys": span(0x3a, 12),
  Numbers: [...span(0x1e, 10), ...span(0x59, 10)],
  // 0xE7 is the Fn key here, so it is not a modifier.
  Modifiers: [...span(0xe0, 7), 0x2b, 0x39],
  Numpad: span(0x53, 17),
};

export type Colors = Record<number, Rgb>;

export function paint(colors: Colors, codes: number[], color: Rgb): Colors {
  return { ...colors, ...Object.fromEntries(codes.map((c) => [c, color])) };
}

/** Every key with its colour, so unpainted keys go dark. */
export function toLighting(colors: Colors): [number, Rgb][] {
  return ALL.map((code) => [code, colors[code] ?? [0, 0, 0]]);
}
