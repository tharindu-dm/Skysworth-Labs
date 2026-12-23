import type { GpuOverclock, GpuTuning } from "./types";

export function defaultTuning(gpu: GpuOverclock): GpuTuning {
  return {
    core_offset_mhz: gpu.core_offset_mhz ?? 0,
    mem_offset_mhz: gpu.mem_offset_mhz ?? 0,
    power_w: gpu.power_w ?? gpu.power_default_w ?? 60,
    locked_core_min_mhz: null,
    locked_core_max_mhz: null,
    locked_mem_min_mhz: null,
    locked_mem_max_mhz: null,
    persistence: gpu.persistence ?? false,
  };
}

export function pcieLabel(gen: number | null, width: number | null): string {
  if (gen === null || width === null) return "—";
  return `PCIe ${gen}.0 x${width}`;
}

/** The power limits the root service accepts: the driver's, but not below 25 W where more is possible. */
export function powerBounds(gpu: GpuOverclock): { min: number; max: number } | null {
  if (gpu.power_min_w === null || gpu.power_max_w === null || gpu.power_min_w >= gpu.power_max_w) return null;
  return { min: Math.max(gpu.power_min_w, Math.min(25, gpu.power_max_w)), max: gpu.power_max_w };
}

export function offsetBounds(gpu: GpuOverclock): { min: number; max: number } {
  const min = Math.max(-250, gpu.core_offset_min ?? -250);
  const max = Math.min(250, gpu.core_offset_max ?? 250);
  return { min, max };
}
