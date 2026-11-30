import { describe, expect, it } from "vitest";
import { href, parse, sectionLabel, SECTIONS } from "./routes";

describe("routes", () => {
  it("opens Home for an empty or unknown address", () => {
    for (const hash of ["", "#", "#/", "#/nothing", "#/constructor", "nonsense"]) {
      expect(parse(hash)).toEqual({ section: "home", tab: null });
    }
  });

  it("falls back to a section's first tab", () => {
    expect(parse("#/laptop")).toEqual({ section: "laptop", tab: "performance" });
    expect(parse("#/laptop/bogus")).toEqual({ section: "laptop", tab: "performance" });
    expect(parse("#/laptop/network")).toEqual({ section: "laptop", tab: "network" });
  });

  it("ignores a tab where a section has none", () => {
    expect(parse("#/mouse/x")).toEqual({ section: "mouse", tab: null });
  });

  it("reads back every address it writes", () => {
    for (const section of SECTIONS) {
      for (const tab of section.tabs.length ? section.tabs.map((t) => t.id) : [null]) {
        const route = { section: section.id, tab };
        expect(parse(href(route))).toEqual(route);
      }
    }
  });

  it("lists the sections, laptop tabs, and gear tabs in order", () => {
    expect(SECTIONS.map((s) => s.id)).toEqual(["home", "laptop", "mouse", "keyboard", "headset", "storage", "gear", "settings"]);
    expect(SECTIONS[1].tabs.map((t) => t.label)).toEqual(["Performance", "Network", "Vitals", "Overclock"]);
    expect(SECTIONS[6].tabs.map((t) => t.label)).toEqual(["Peripherals", "Hardware Tree"]);
    expect(parse("#/gear")).toEqual({ section: "gear", tab: "devices" });
    expect(parse("#/gear/inventory")).toEqual({ section: "gear", tab: "inventory" });
    expect(sectionLabel(SECTIONS[1], "desktop")).toBe("Desktop");
    expect(sectionLabel(SECTIONS[1], "laptop")).toBe("Laptop");
  });

  it("has built all laptop tabs, Storage, My Gear, and Settings", () => {
    expect(SECTIONS[1].tabs.map((t) => t.milestone)).toEqual([undefined, undefined, undefined, undefined]);
    expect(SECTIONS[5].milestone).toBeUndefined();
    expect(SECTIONS[6].milestone).toBeUndefined();
    expect(SECTIONS[7].milestone).toBeUndefined();
  });
});
