/** Every place the window can show. The sidebar and tabs are drawn from this. */
export type SectionId = "home" | "laptop" | "mouse" | "keyboard" | "headset" | "storage" | "gear" | "settings";

export interface Tab {
  id: string;
  label: string;
  /** Set while the page is not built: the stage that brings it, and what it will do. */
  milestone?: string;
  about?: string;
}

export interface Section {
  id: SectionId;
  label: string;
  tabs: Tab[];
  milestone?: string;
  about?: string;
}

export const SECTIONS: Section[] = [
  { id: "home", label: "Home", tabs: [] },
  {
    id: "laptop",
    label: "Laptop",
    tabs: [
      { id: "performance", label: "Performance" },
      { id: "network", label: "Network" },
      { id: "vitals", label: "Vitals" },
      { id: "overclock", label: "Overclock" },
    ],
  },
  { id: "mouse", label: "Mouse", tabs: [] },
  { id: "keyboard", label: "Keyboard", tabs: [] },
  { id: "headset", label: "Headset", tabs: [] },
  { id: "storage", label: "Storage", tabs: [] },
  {
    id: "gear",
    label: "My Gear",
    tabs: [
      { id: "devices", label: "Peripherals" },
      { id: "inventory", label: "Hardware Tree" },
    ],
  },
  { id: "settings", label: "Settings", tabs: [] },
];

export function sectionLabel(section: Section, chassis?: "laptop" | "desktop" | "unknown"): string {
  if (section.id === "laptop" && chassis === "desktop") return "Desktop";
  return section.label;
}

export interface Route {
  section: SectionId;
  tab: string | null;
}

/** Reads an address like `#/laptop/network`; anything unknown opens Home. */
export function parse(hash: string): Route {
  const [start, id, wanted] = hash.split("/");
  const section = start === "#" ? SECTIONS.find((s) => s.id === id) : undefined;
  if (!section) return { section: "home", tab: null };
  const tab = section.tabs.find((t) => t.id === wanted) ?? section.tabs[0];
  return { section: section.id, tab: tab?.id ?? null };
}

export function href(route: Route): string {
  return route.tab ? `#/${route.section}/${route.tab}` : `#/${route.section}`;
}
