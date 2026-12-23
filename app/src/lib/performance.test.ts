import { describe, expect, it } from "vitest";
import { fanOptions, modeOptions, readings } from "./performance";

const full = { cpu_c: 71, fans_rpm: [3199, 2722], fan: "auto", fan_control: true, fan_max: true, mode: "cool", limit_w: 25, cool_blocked: null, root: null } as const;

describe("performance", () => {
  it("writes the readings with their units", () => {
    expect(readings({ ...full, fans_rpm: [3199, 2722] })).toEqual([
      { label: "Processor", value: "71 °C" },
      { label: "Fan 1", value: "3199 RPM" },
      { label: "Fan 2", value: "2722 RPM" },
      { label: "Power limit", value: "25 W" },
    ]);
    expect(readings({ ...full, fans_rpm: [3199, 2722] }, "F")[0]).toEqual({
      label: "Processor",
      value: "160 °F",
    });
  });

  it("says when a reading is not available instead of showing zero", () => {
    const empty = { cpu_c: null, fans_rpm: [], fan: null, fan_control: false, fan_max: false, mode: null, limit_w: null, cool_blocked: null, root: null };
    expect(readings(empty).map((r) => [r.label, r.value])).toEqual([
      ["Processor", "Not available"],
      ["Fans", "Not available"],
      ["Power limit", "Not available"],
    ]);
  });

  it("offers only what can work without the root service", () => {
    const blocked = (options: { id: string; disabled: boolean }[]) =>
      options.filter((o) => o.disabled).map((o) => o.id);
    expect(blocked(modeOptions(null))).toEqual([]);
    expect(blocked(modeOptions("not installed"))).toEqual(["cool"]);
    expect(blocked(modeOptions(null, "already 15 W"))).toEqual(["cool"]);
    expect(modeOptions(null, "already 15 W")[0].about).toBe("already 15 W");
    expect(blocked(fanOptions("not installed"))).toEqual(["auto", "max"]);
    expect(blocked(fanOptions(null, true, "laptop", false))).toEqual(["max"]);
  });
});
