/** Keeps a page current: reads at an interval, and lets a change overtake a read that is still waiting. */
export function watch<T>(
  read: () => Promise<T>,
  to: { value: (value: T) => void; error: (reason: string | null) => void },
  ms: number,
) {
  let version = 0;
  let reading = false;
  let changing = false;
  let refused = false;
  let stopped = false;

  async function tick() {
    if (reading || changing || stopped) return;
    reading = true;
    const at = version;
    try {
      const value = await read();
      if (at !== version || stopped) return;
      to.value(value);
      // Why a change failed stays readable; only a read's own trouble clears itself.
      if (!refused) to.error(null);
    } catch (e) {
      if (at === version && !stopped) to.error(String(e));
    } finally {
      reading = false;
    }
  }

  /** Applies a change that answers with the new state. Returns whether it worked. */
  async function change(act: () => Promise<T>): Promise<boolean> {
    if (changing) return false;
    changing = true;
    version++;
    try {
      const value = await act();
      refused = false;
      to.value(value);
      to.error(null);
      return true;
    } catch (e) {
      refused = true;
      to.error(String(e));
      return false;
    } finally {
      changing = false;
    }
  }

  const timer = setInterval(tick, ms);
  void tick();
  return {
    change,
    stop() {
      stopped = true;
      clearInterval(timer);
    },
  };
}
