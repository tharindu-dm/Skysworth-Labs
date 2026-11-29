import type { BatteryHealth } from "./types";

export function formatWh(wh: number | null): string {
  return wh === null ? "—" : `${wh.toFixed(2)} Wh`;
}

export function batterySummary(bat: BatteryHealth): string {
  const parts = [`${bat.capacity_pct}% (${bat.status})`];
  if (bat.health_pct !== null) parts.push(`${bat.health_pct.toFixed(1)}% health`);
  if (bat.cycle_count !== null) parts.push(`${bat.cycle_count} cycles`);
  return parts.join(" · ");
}
