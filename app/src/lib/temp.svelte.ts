import type { TempUnit } from "./temp";

const STORAGE_KEY = "skysworthlabs.temp_unit";

function loadUnit(): TempUnit {
  try {
    return typeof localStorage !== "undefined" && localStorage.getItem(STORAGE_KEY) === "F" ? "F" : "C";
  } catch {
    return "C";
  }
}

let unit = $state<TempUnit>(loadUnit());

export function getTempUnit(): TempUnit {
  return unit;
}

export function setTempUnit(next: TempUnit): void {
  unit = next;
  try {
    if (typeof localStorage !== "undefined") {
      localStorage.setItem(STORAGE_KEY, next);
    }
  } catch {
    // Ignore storage quota / sandbox restrictions.
  }
}

export function toggleTempUnit(): void {
  setTempUnit(unit === "C" ? "F" : "C");
}
