import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { watch } from "./watch";

/** A reply the test settles when it likes. */
function later<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((a, b) => ([resolve, reject] = [a, b]));
  return { promise, resolve, reject };
}

describe("watch", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("reads at once, then at the interval, until stopped", async () => {
    let n = 0;
    const seen: number[] = [];
    const page = watch(async () => ++n, { value: (v) => seen.push(v), error: () => {} }, 2000);
    await vi.advanceTimersByTimeAsync(4000);
    page.stop();
    await vi.advanceTimersByTimeAsync(4000);
    expect(seen).toEqual([1, 2, 3]);
  });

  it("does not start a read while one is still waiting", async () => {
    const slow = later<number>();
    const read = vi.fn(() => slow.promise);
    const page = watch(read, { value: () => {}, error: () => {} }, 1000);
    await vi.advanceTimersByTimeAsync(5000);
    expect(read).toHaveBeenCalledTimes(1);
    page.stop();
  });

  it("drops a read that was overtaken by a change", async () => {
    const old = later<string>();
    const seen: string[] = [];
    const page = watch(() => old.promise, { value: (v) => seen.push(v), error: () => {} }, 1000);
    expect(await page.change(async () => "changed")).toBe(true);
    old.resolve("stale");
    await vi.advanceTimersByTimeAsync(0);
    expect(seen).toEqual(["changed"]);
    page.stop();
  });

  it("keeps a failed change's reason until a later change succeeds", async () => {
    const errors: (string | null)[] = [];
    const page = watch(async () => 1, { value: () => {}, error: (e) => errors.push(e) }, 1000);
    expect(await page.change(async () => Promise.reject("refused"))).toBe(false);
    await vi.advanceTimersByTimeAsync(3000);
    expect(errors.at(-1)).toBe("refused");
    await page.change(async () => 2);
    expect(errors.at(-1)).toBe(null);
    page.stop();
  });

  it("reports a failed read and clears it when reading works again", async () => {
    let fail = true;
    const errors: (string | null)[] = [];
    const page = watch(
      async () => (fail ? Promise.reject("gone") : 1),
      { value: () => {}, error: (e) => errors.push(e) },
      1000,
    );
    await vi.advanceTimersByTimeAsync(0);
    expect(errors.at(-1)).toBe("gone");
    fail = false;
    await vi.advanceTimersByTimeAsync(1000);
    expect(errors.at(-1)).toBe(null);
    page.stop();
  });
});
