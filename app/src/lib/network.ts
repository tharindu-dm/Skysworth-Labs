import type { AppRule, NetworkView } from "./types";

export function bytes(count: number): string {
  const units = ["B", "kB", "MB", "GB", "TB"];
  let value = count;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit++;
  }
  return `${unit > 0 && value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
}

export interface Row {
  id: string;
  name: string;
  running: boolean;
  up: number;
  down: number;
  rule: AppRule;
}

/** The apps the service reports, plus any with a choice that are not running; by name, so rows stay put. */
export function rows(view: NetworkView): Row[] {
  // Ids come from other programs, so only a record's own entries count.
  const own = <T>(record: Record<string, T>, key: string) =>
    Object.hasOwn(record, key) ? record[key] : undefined;
  const seen = new Map((view.state?.apps ?? []).map((app) => [app.id, app]));
  const ids = new Set([...seen.keys(), ...Object.keys(view.config.apps)]);
  return [...ids]
    .map((id) => {
      const app = seen.get(id);
      return {
        id,
        name: own(view.names, id) ?? id,
        running: app?.running ?? false,
        up: app?.up ?? 0,
        down: app?.down ?? 0,
        rule: own(view.config.apps, id) ?? { link: "auto" as const, blocked: false },
      };
    })
    .sort((a, b) => a.name.localeCompare(b.name, "en", { sensitivity: "base" }) || a.id.localeCompare(b.id));
}
