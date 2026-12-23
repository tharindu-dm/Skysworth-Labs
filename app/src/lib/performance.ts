import { formatTemp, type TempUnit } from "./temp";
import type { FanMode, PerfMode, Performance } from "./types";

export function readings(now: Performance, unit: TempUnit = "C"): { label: string; value: string }[] {
  const text = (value: number | null, suffix: string) => (value === null ? "Not available" : `${value} ${suffix}`);
  const fans = now.fans_rpm.length
    ? now.fans_rpm.map((rpm, i) => ({ label: `Fan ${i + 1}`, value: text(rpm, "RPM") }))
    : [{ label: "Fans", value: text(null, "RPM") }];
  return [
    { label: "Processor", value: now.cpu_c === null ? "Not available" : formatTemp(now.cpu_c, unit) },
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

/** `root` is why the root service cannot be used, `coolBlocked` why Cool would do nothing; null when neither. */
export function modeOptions(root: string | null, coolBlocked: string | null = null): Option<PerfMode>[] {
  return [
    {
      id: "cool",
      label: "Cool",
      about: coolBlocked ?? "Limits the processor to 25 W for lower temperatures and quieter fans.",
      disabled: root !== null || coolBlocked !== null,
    },
    { id: "powersave", label: "Powersave", about: "The system's power-saver profile for quiet, low-draw operation.", disabled: false },
    { id: "balanced", label: "Balanced", about: "The system's balanced power profile.", disabled: false },
    { id: "performance", label: "Performance", about: "The system's performance power profile.", disabled: false },
  ];
}

export function fanOptions(
  root: string | null,
  fanControl = true,
  chassis?: "laptop" | "desktop" | "unknown",
  fanMax = true,
): Option<FanMode>[] {
  const disabled = root !== null || !fanControl;
  const host = chassis === "desktop" ? "system's" : "laptop's";
  return [
    { id: "auto", label: "Auto", about: `The ${host} firmware controls the fans.`, disabled },
    {
      id: "max",
      label: "Max",
      about: fanMax || !fanControl ? "Runs fans at full speed." : "This laptop's fan driver has no full speed setting.",
      disabled: disabled || !fanMax,
    },
  ];
}
