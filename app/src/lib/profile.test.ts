import { describe, expect, test } from "vitest";
import { addStage, problem, removeStage, same, setStage, snapDpi, stages } from "./profile";
import type { Mouse, ProfileSettings } from "./types";

const mouse = { dpi_min: 100, dpi_max: 25600, dpi_step: 50, supported_rates_ms: [1, 2, 4, 8] } as Mouse;
const base: ProfileSettings = {
  report_rate_ms: 1,
  dpi: [400, 800, 1600, 0, 0],
  default_dpi_index: 2,
  shift_dpi_index: 0,
};

describe("DPI stages", () => {
  test("lists only the used stages", () => {
    expect(stages(base)).toEqual([400, 800, 1600]);
  });

  test("snaps to what the sensor accepts", () => {
    expect(snapDpi(mouse, 826)).toBe(850);
    expect(snapDpi(mouse, 5)).toBe(100);
    expect(snapDpi(mouse, 999999)).toBe(25600);
    expect(snapDpi(mouse, Number.NaN)).toBe(100);
  });

  test("changes one stage", () => {
    expect(setStage(mouse, base, 1, 1210).dpi).toEqual([400, 1200, 1600, 0, 0]);
    expect(base.dpi[1]).toBe(800);
  });

  test("adds a stage until all five are used", () => {
    const four = addStage(mouse, base);
    expect(four.dpi).toEqual([400, 800, 1600, 3200, 0]);
    const full = addStage(mouse, addStage(mouse, four));
    expect(stages(full)).toHaveLength(5);
  });

  test("removing a stage keeps default and shift on the same values", () => {
    const next = removeStage(base, 1);
    expect(next.dpi).toEqual([400, 1600, 0, 0, 0]);
    expect(next.default_dpi_index).toBe(1);
    expect(next.shift_dpi_index).toBe(0);
  });

  test("removing the default stage moves the default to a used one", () => {
    const next = removeStage(base, 2);
    expect(next.default_dpi_index).toBe(1);
  });

  test("never removes the last stage", () => {
    const one: ProfileSettings = { ...base, dpi: [800, 0, 0, 0, 0], default_dpi_index: 0 };
    expect(removeStage(one, 0)).toEqual(one);
  });
});

describe("validation", () => {
  test("accepts what the mouse accepts", () => {
    expect(problem(mouse, base)).toBeNull();
  });

  test("explains what is wrong", () => {
    expect(problem(mouse, { ...base, report_rate_ms: 3 })).toMatch(/polling/i);
    expect(problem(mouse, { ...base, dpi: [825, 800, 1600, 0, 0] })).toMatch(/DPI/);
    expect(problem(mouse, { ...base, default_dpi_index: 3 })).toMatch(/default/i);
  });

  test("detects unsaved changes", () => {
    expect(same(base, { ...base, dpi: [...base.dpi] })).toBe(true);
    expect(same(base, { ...base, report_rate_ms: 2 })).toBe(false);
  });
});
