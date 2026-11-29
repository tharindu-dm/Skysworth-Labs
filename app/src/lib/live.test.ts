import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { latestOnly } from "./live";

describe("live preview sending", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  test("sends the first value at once, then only the newest", async () => {
    const sent: number[] = [];
    const push = latestOnly<number>(async (v) => void sent.push(v), 50);
    push(1);
    push(2);
    push(3);
    await vi.advanceTimersByTimeAsync(200);
    expect(sent).toEqual([1, 3]);
  });

  test("never has two sends running", async () => {
    let running = 0;
    let most = 0;
    const push = latestOnly<number>(async () => {
      most = Math.max(most, ++running);
      await new Promise((r) => setTimeout(r, 100));
      running--;
    }, 10);
    for (let i = 0; i < 10; i++) {
      push(i);
      await vi.advanceTimersByTimeAsync(30);
    }
    await vi.advanceTimersByTimeAsync(500);
    expect(most).toBe(1);
  });

  test("keeps going after a failed send", async () => {
    const sent: number[] = [];
    const push = latestOnly<number>(async (v) => {
      if (v === 1) throw new Error("unplugged");
      sent.push(v);
    }, 10);
    push(1);
    await vi.advanceTimersByTimeAsync(50);
    push(2);
    await vi.advanceTimersByTimeAsync(50);
    expect(sent).toEqual([2]);
  });
});
