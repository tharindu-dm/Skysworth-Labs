import { describe, expect, it } from "vitest";
import { formatTemp, toDisplayTemp } from "./temp";

describe("temperature formatting", () => {
  it("converts Celsius to Fahrenheit and formats nulls safely", () => {
    expect(toDisplayTemp(0, "F")).toBe(32);
    expect(toDisplayTemp(100, "F")).toBe(212);
    expect(formatTemp(50, "C")).toBe("50 °C");
    expect(formatTemp(50, "F")).toBe("122 °F");
    expect(formatTemp(null, "F")).toBe("—");
  });
});
