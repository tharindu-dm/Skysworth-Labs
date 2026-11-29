import type { Mouse, ProfileSettings } from "./types";

export const STAGES = 5;

export function stages(s: ProfileSettings): number[] {
  const end = s.dpi.indexOf(0);
  return s.dpi.slice(0, end === -1 ? STAGES : end);
}

export function snapDpi(mouse: Mouse, value: number): number {
  if (!Number.isFinite(value)) return mouse.dpi_min;
  const step = mouse.dpi_step || 1;
  const snapped = mouse.dpi_min + Math.round((value - mouse.dpi_min) / step) * step;
  return Math.min(mouse.dpi_max, Math.max(mouse.dpi_min, snapped));
}

function pad(used: number[]): number[] {
  return [...used, ...Array<number>(STAGES - used.length).fill(0)];
}

export function setStage(mouse: Mouse, s: ProfileSettings, index: number, value: number): ProfileSettings {
  const used = stages(s);
  used[index] = snapDpi(mouse, value);
  return { ...s, dpi: pad(used) };
}

/** Appends a stage at double the last one. */
export function addStage(mouse: Mouse, s: ProfileSettings): ProfileSettings {
  const used = stages(s);
  if (used.length >= STAGES) return s;
  const last = used.at(-1) ?? mouse.dpi_min;
  return { ...s, dpi: pad([...used, snapDpi(mouse, last * 2)]) };
}

export function removeStage(s: ProfileSettings, index: number): ProfileSettings {
  const used = stages(s);
  if (used.length <= 1) return s;
  used.splice(index, 1);
  const shifted = (i: number) => Math.min(i > index ? i - 1 : i, used.length - 1);
  return {
    ...s,
    dpi: pad(used),
    default_dpi_index: shifted(s.default_dpi_index),
    shift_dpi_index: shifted(s.shift_dpi_index),
  };
}

/** Why these settings cannot be saved, or null. The service checks again. */
export function problem(mouse: Mouse, s: ProfileSettings): string | null {
  const used = stages(s);
  if (!mouse.supported_rates_ms.includes(s.report_rate_ms)) return "Pick a supported polling rate.";
  if (used.length === 0) return "Add at least one DPI stage.";
  if (used.some((d) => snapDpi(mouse, d) !== d)) return "A DPI value is not supported by the sensor.";
  if (s.default_dpi_index >= used.length || s.shift_dpi_index >= used.length) {
    return "The default and shift DPI must be existing stages.";
  }
  return null;
}

export function same(a: ProfileSettings, b: ProfileSettings): boolean {
  return (
    a.report_rate_ms === b.report_rate_ms &&
    a.default_dpi_index === b.default_dpi_index &&
    a.shift_dpi_index === b.shift_dpi_index &&
    a.dpi.length === b.dpi.length &&
    a.dpi.every((d, i) => d === b.dpi[i])
  );
}
