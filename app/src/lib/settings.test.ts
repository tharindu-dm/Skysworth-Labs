import { describe, expect, it } from "vitest";
import { batterySummary, formatWh } from "./settings";

describe("settings helpers", () => {
  it("formats battery summary and watt-hours", () => {
    expect(formatWh(null)).toBe("—");
    expect(formatWh(67.159)).toBe("67.16 Wh");
    expect(
      batterySummary({
        status: "Full",
        capacity_pct: 100,
        cycle_count: 37,
        health_pct: 95.84,
        energy_full_wh: 67.16,
        energy_design_wh: 70.07,
      }),
    ).toBe("100% (Full) · 95.8% health · 37 cycles");
  });
});
