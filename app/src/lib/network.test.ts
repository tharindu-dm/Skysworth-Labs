import { describe, expect, it } from "vitest";
import { bytes, rows } from "./network";
import type { NetworkView } from "./types";

describe("network", () => {
  it("writes byte counts shortly", () => {
    expect([0, 999, 1000, 81_000, 4_200_000, 918_000_000, 1_340_000_000].map(bytes)).toEqual([
      "0 B", "999 B", "1.0 kB", "81 kB", "4.2 MB", "918 MB", "1.3 GB",
    ]);
  });

  const view: NetworkView = {
    config: { enabled: true, other: "auto", apps: { steam: { link: "auto", blocked: true } } },
    state: {
      enabled: true, ethernet: "eno1", wifi: null, paused: null, error: null,
      apps: [
        { id: "zen", running: true, up: 5, down: 6 },
        { id: "org.kde.konsole", running: true, up: 0, down: 0 },
      ],
    },
    names: { zen: "Zen Browser", "org.kde.konsole": "Konsole" },
    root: null,
  };

  it("lists running apps and apps with a choice, by name", () => {
    expect(rows(view).map((r) => [r.name, r.running, r.rule.blocked, r.down])).toEqual([
      ["Konsole", true, false, 0],
      ["steam", false, true, 0],
      ["Zen Browser", true, false, 6],
    ]);
  });

  it("still lists chosen apps when the root service is away", () => {
    expect(rows({ ...view, state: null }).map((r) => r.id)).toEqual(["steam"]);
  });

  it("does not mistake an id for a built-in property", () => {
    const odd = { ...view, config: { ...view.config, apps: {} }, names: {} };
    odd.state = { ...view.state!, apps: [{ id: "constructor", running: true, up: 0, down: 0 }] };
    expect(rows(odd)[0]).toMatchObject({ name: "constructor", rule: { link: "auto", blocked: false } });
  });
});
