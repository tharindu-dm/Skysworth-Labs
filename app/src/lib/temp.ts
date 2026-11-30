export type TempUnit = "C" | "F";

export function toDisplayTemp(celsius: number, unit: TempUnit): number {
  return unit === "F" ? Math.round((celsius * 9) / 5 + 32) : Math.round(celsius);
}

export function formatTemp(celsius: number | null | undefined, unit: TempUnit = "C"): string {
  if (celsius === null || celsius === undefined) return "—";
  return `${toDisplayTemp(celsius, unit)} °${unit}`;
}
