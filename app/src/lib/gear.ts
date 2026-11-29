import type { UsbNode } from "./types";

export interface FlatUsbNode {
  node: UsbNode;
  depth: number;
}

export function flattenUsb(nodes: readonly UsbNode[], depth = 0): FlatUsbNode[] {
  const out: FlatUsbNode[] = [];
  for (const node of nodes) {
    out.push({ node, depth });
    if (node.children.length > 0) {
      out.push(...flattenUsb(node.children, depth + 1));
    }
  }
  return out;
}

export function formatSpeed(mbps: number | null): string {
  if (mbps === null) return "";
  if (mbps >= 1000) return `${mbps / 1000} Gbps`;
  return `${mbps} Mbps`;
}
