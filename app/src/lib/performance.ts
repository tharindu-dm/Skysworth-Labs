import type { FanMode, PerfMode, Performance } from "./types";

export function readings(now: Performance): { label: string; value: string }[] {
  const text = (value: number | null, unit: string) => (value === null ? "Not available" : `${value} ${unit}`);
  const fans = now.fans_rpm.length
    ? now.fans_rpm.map((rpm, i) => ({ label: `Fan ${i + 1}`, value: text(rpm, "RPM") }))
    : [{ label: "Fans", value: text(null, "RPM") }];
  return [
    { label: "Processor", value: text(now.cpu_c, "°C") },
    ...fans,
    { label: "Power limit", value: text(now.limit_w, "W") },
  ];
}

export interface Option<Id extends string> {
  id: Id;
  label: string;
  about: string;
  disabled: boolean;
}

/** `root` is why the root service cannot be used, or null when it can. */
export function modeOptions(root: string | null): Option<PerfMode>[] {
  return [
    {
      id: "cool",
      label: "Cool",
      about: "Limits the processor to 25 W. Under load it ran about 25 °C cooler after a minute, and slower.",
      disabled: root !== null,
    },
    { id: "balanced", label: "Balanced", about: "The system's balanced power profile.", disabled: false },
    { id: "performance", label: "Performance", about: "The system's performance power profile.", disabled: false },
  ];
}

export function fanOptions(root: string | null, fanControl = true): Option<FanMode>[] {
  const disabled = root !== null || !fanControl;
  return [
    { id: "auto", label: "Auto", about: "The laptop's firmware controls the fans.", disabled },
    { id: "max", label: "Max", about: "Both fans at full speed. Loud.", disabled },
  ];
}
