import { expect, it } from "vitest";
import { reviewAction, reviewRest } from "./storage";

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
