import { describe, expect, it } from "vitest";
import { cpuDetail, formatGb, gpuDetail, memoryPct } from "./vitals";
import type { Vitals } from "./types";

describe("vitals helpers", () => {
  it("computes memory percentage and handles zero total", () => {
    expect(memoryPct({ used_mb: 8192, total_mb: 16384, swap_used_mb: 0, swap_total_mb: 4096 })).toBe(50);
    expect(memoryPct({ used_mb: 0, total_mb: 0, swap_used_mb: 0, swap_total_mb: 0 })).toBeNull();
  });

  it("formats gigabytes and CPU/GPU details", () => {
    expect(formatGb(16384)).toBe("16.0 GB");
    const sample: Vitals = {
      cpu: { usage_pct: 22.5, temp_c: 55, freq_mhz: 2450, cores: 16 },
      gpu: { name: "RTX 3050 Ti", usage_pct: 10, mem_used_mb: 512, mem_total_mb: 4096, temp_c: 48, power_w: 12.3 },
      memory: { used_mb: 8192, total_mb: 16384, swap_used_mb: 0, swap_total_mb: 4096 },
      drives: [],
      processes: [],
    };
    expect(cpuDetail(sample)).toBe("16 threads · 2.45 GHz");
    expect(gpuDetail(sample)).toBe("0.5 / 4.0 GB · 12.3 W");
  });
});
