import { expect, it } from "vitest";
import { explain, reviewAction, reviewRest } from "./storage";

const review = (remove: number, replace: number, examples: string[] = []) => ({ remove, replace, examples, plan: "" });

it("says exactly what agreeing to a review does", () => {
  expect(reviewAction(review(1, 0))).toBe("Remove 1 file");
  expect(reviewAction(review(0, 3))).toBe("Replace 3 files");
  expect(reviewAction(review(1200, 1))).toBe("Remove 1,200 files, replace 1 file");
});

it("counts the files a review does not name", () => {
  expect(reviewRest(review(4, 3, ["a", "b", "c", "d", "e"]))).toBe(2);
  expect(reviewRest(review(1, 0, ["a"]))).toBe(0);
});

it("a service that is older than the app is named as the reason", () => {
  const refused = "bad request: unknown variant `restore_snapshot`, expected one of `state`, `storage`";
  expect(explain(refused)).toContain("systemctl --user restart skysworthlabsd");
  expect(explain("target drive is not mounted")).toBe("target drive is not mounted");
});
