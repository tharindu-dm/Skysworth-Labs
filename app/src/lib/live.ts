/**
 * Sends values one at a time, at most every `interval` ms, skipping any that
 * were replaced while waiting. Failures are dropped: the next value retries.
 */
export function latestOnly<T>(send: (value: T) => Promise<unknown>, interval: number) {
  let waiting: { value: T } | null = null;
  let running = false;

  async function drain() {
    running = true;
    while (waiting) {
      const { value } = waiting;
      waiting = null;
      await send(value).catch(() => {});
      await new Promise((r) => setTimeout(r, interval));
    }
    running = false;
  }

  return (value: T) => {
    waiting = { value };
    if (!running) void drain();
  };
}
