import { describe, expect, it } from "vitest";
import { defaultTuning, offsetBounds, pcieLabel, powerBounds } from "./overclock";
import type { GpuOverclock } from "./types";

describe("overclock helpers", () => {
  const gpu: GpuOverclock = {
    name: "RTX 3050 Ti",
    core_mhz: 210,
    core_max_mhz: 2100,
    mem_mhz: 375,
    mem_max_mhz: 5871,
    power_draw_w: 5.5,
    power_w: 60,
    power_default_w: 60,
    power_min_w: 1,
    power_max_w: 75,
    core_offset_mhz: 75,
    core_offset_min: -1000,
    core_offset_max: 200,
    mem_offset_mhz: 200,
    persistence: true,
    pstate: "P8",
    pcie_gen: 4,
    pcie_width: 8,
    throttle_reasons: ["GPU Idle"],
  };

  it("clamps core offset bounds to safe limits", () => {
    expect(offsetBounds(gpu)).toEqual({ min: -250, max: 200 });
  });

  it("offers only power limits the root service accepts", () => {
    expect(powerBounds(gpu)).toEqual({ min: 25, max: 75 });
    expect(powerBounds({ ...gpu, power_min_w: 5, power_max_w: 20 })).toEqual({ min: 20, max: 20 });
    expect(powerBounds({ ...gpu, power_min_w: 45, power_max_w: 45 })).toBeNull();
    expect(powerBounds({ ...gpu, power_max_w: null })).toBeNull();
  });

  it("formats PCIe link and builds default tuning", () => {
    expect(pcieLabel(4, 8)).toBe("PCIe 4.0 x8");
    expect(pcieLabel(null, 8)).toBe("—");
    expect(defaultTuning(gpu)).toEqual({
      core_offset_mhz: 75,
      mem_offset_mhz: 200,
      power_w: 60,
      locked_core_min_mhz: null,
      locked_core_max_mhz: null,
      locked_mem_min_mhz: null,
      locked_mem_max_mhz: null,
      persistence: true,
    });
  });
});
