import { describe, expect, test } from "vitest";
import { css, hsvToRgb, rgbToHsv, wheelHue } from "./color";

describe("colour maths", () => {
  test.each([
    [[255, 0, 0], [0, 1, 1]],
    [[0, 255, 0], [120, 1, 1]],
    [[0, 0, 255], [240, 1, 1]],
    [[255, 255, 255], [0, 0, 1]],
    [[0, 0, 0], [0, 0, 0]],
  ])("%j converts both ways", (rgb, hsv) => {
    expect(rgbToHsv(rgb)).toEqual(hsv);
    expect(hsvToRgb(hsv[0], hsv[1], hsv[2])).toEqual(rgb);
  });

  test("formats for CSS", () => {
    expect(css([0, 220, 255])).toBe("rgb(0 220 255)");
  });

  test("reads the hue clockwise from the top of the wheel", () => {
    expect(wheelHue(0, -1)).toBe(0);
    expect(wheelHue(1, 0)).toBe(90);
    expect(wheelHue(0, 1)).toBe(180);
    expect(wheelHue(-1, 0)).toBe(270);
  });
});
