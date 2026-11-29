import { describe, expect, it } from "vitest";
import { flattenUsb, formatSpeed } from "./gear";
import type { UsbNode } from "./types";

describe("gear helpers", () => {
  it("flattens nested USB hubs with depth", () => {
    const tree: UsbNode[] = [
      {
        bus: 3,
        dev: 1,
        port: "usb3",
        vendor_id: "1d6b",
        product_id: "0002",
        name: "xHCI Host",
        is_hub: true,
        speed_mbps: 480,
        page: null,
        children: [
          {
            bus: 3,
            dev: 5,
            port: "3-4",
            vendor_id: "046d",
            product_id: "c08b",
            name: "G502 HERO",
            is_hub: false,
            speed_mbps: 12,
            page: "#/mouse",
            children: [],
          },
        ],
      },
    ];
    expect(flattenUsb(tree).map((x) => [x.node.name, x.depth])).toEqual([
      ["xHCI Host", 0],
      ["G502 HERO", 1],
    ]);
  });

  it("formats USB link speeds", () => {
    expect(formatSpeed(null)).toBe("");
    expect(formatSpeed(480)).toBe("480 Mbps");
    expect(formatSpeed(5000)).toBe("5 Gbps");
    expect(formatSpeed(10000)).toBe("10 Gbps");
  });
});
