import { describe, expect, test } from "vitest";
import { GROUPS, KEYS, paint, toLighting } from "./keys";

describe("keyboard layout", () => {
  test("every key has its own light address", () => {
    const codes = KEYS.map((k) => k.code);
    expect(new Set(codes).size).toBe(104);
  });

  // Found on the real G512: Fn stayed unlit while it had no address.
  test("Fn sits at the right Super address", () => {
    expect(KEYS.find((k) => k.label === "Fn")?.code).toBe(0xe7);
  });

  test("quick groups use USB key codes", () => {
    expect(GROUPS.WASD).toEqual([0x1a, 0x04, 0x16, 0x07]);
    expect(GROUPS["F keys"]).toEqual([...Array(12).keys()].map((i) => 0x3a + i));
    expect(GROUPS.Arrows).toEqual([0x52, 0x50, 0x51, 0x4f]);
    expect(GROUPS.Modifiers).toContain(0xe0);
    expect(GROUPS.All).toHaveLength(KEYS.length);
  });

  test("painting changes only the chosen keys", () => {
    const first = paint({}, [4], [1, 2, 3]);
    const second = paint(first, [5], [9, 9, 9]);
    expect(first).toEqual({ 4: [1, 2, 3] });
    expect(second).toEqual({ 4: [1, 2, 3], 5: [9, 9, 9] });
  });

  test("sends every key, black where unpainted", () => {
    const keys = toLighting({ 4: [1, 2, 3] });
    expect(keys).toHaveLength(KEYS.length);
    expect(keys).toContainEqual([4, [1, 2, 3]]);
    expect(keys).toContainEqual([5, [0, 0, 0]]);
  });
});
