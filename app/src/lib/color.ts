import type { Rgb } from "./types";

/** Hue in degrees, saturation and value from 0 to 1. */
export function hsvToRgb(h: number, s: number, v: number): Rgb {
  const channel = (n: number) => {
    const k = (n + h / 60) % 6;
    return Math.round(255 * (v - v * s * Math.max(0, Math.min(k, 4 - k, 1))));
  };
  return [channel(5), channel(3), channel(1)];
}

export function rgbToHsv([r, g, b]: Rgb): [number, number, number] {
  const max = Math.max(r, g, b);
  const span = max - Math.min(r, g, b);
  let h = 0;
  if (span) {
    if (max === r) h = ((g - b) / span + 6) % 6;
    else if (max === g) h = (b - r) / span + 2;
    else h = (r - g) / span + 4;
  }
  return [Math.round(h * 60), max ? span / max : 0, max / 255];
}

export const css = ([r, g, b]: Rgb) => `rgb(${r} ${g} ${b})`;

/** Hue at a point relative to the wheel's centre: 0 at the top, clockwise. */
export function wheelHue(x: number, y: number): number {
  return Math.round(((Math.atan2(x, -y) * 180) / Math.PI + 360) % 360);
}
