import type { Effect, Rgb } from "./types";

export const EFFECTS: Record<Effect["effect"], string> = {
  static: "Fixed colour",
  breathe: "Breathing",
  cycle: "Colour cycle",
  off: "Off",
};

export const colorOf = (e: Effect): Rgb | null => ("color" in e ? e.color : null);

/** Switches effect type, keeping the colour, speed and brightness where they apply. */
export function changeEffect(from: Effect, to: Effect["effect"]): Effect {
  const color = colorOf(from) ?? [0, 170, 230];
  const period_ms = "period_ms" in from ? from.period_ms : 5000;
  const brightness = "brightness" in from ? from.brightness : 100;
  switch (to) {
    case "off":
      return { effect: to };
    case "static":
      return { effect: to, color };
    case "breathe":
      return { effect: to, color, period_ms, brightness };
    case "cycle":
      return { effect: to, period_ms, brightness };
  }
}

/** CSS for showing a moving effect in the drawings. */
export function motion(e: Effect | undefined): string {
  if (e?.effect === "breathe") return `breathe ${e.period_ms}ms ease-in-out infinite`;
  if (e?.effect === "cycle") return `cycle ${e.period_ms}ms linear infinite`;
  return "none";
}
