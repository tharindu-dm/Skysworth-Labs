import type { MirrorReview } from "./types";

const files = (count: number) => (count === 1 ? "1 file" : `${count.toLocaleString("en")} files`);

/** The words on the button that agrees to a review. */
export function reviewAction({ remove, replace }: MirrorReview): string {
  if (remove > 0 && replace > 0) return `Remove ${files(remove)}, replace ${files(replace)}`;
  return remove > 0 ? `Remove ${files(remove)}` : `Replace ${files(replace)}`;
}

/** How many files a review concerns beyond the ones it names. */
export function reviewRest({ remove, replace, examples }: MirrorReview): number {
  return Math.max(0, remove + replace - examples.length);
}

/** An error in words that help. A service from before an update does not know the newer requests. */
export function explain(error: string): string {
  if (!error.includes("unknown variant")) return error;
  return "The background service is older than this app, so nothing was changed. Restart it with: systemctl --user restart skysworthlabsd";
}
