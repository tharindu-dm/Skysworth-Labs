import type { MemoryVitals, Vitals } from "./types";

export function memoryPct(mem: MemoryVitals): number | null {
  if (mem.total_mb <= 0) return null;
  return Math.min(100, (mem.used_mb / mem.total_mb) * 100);
}

export function formatGb(mb: number): string {
  return `${(mb / 1024).toFixed(1)} GB`;
}

export function gpuDetail(vitals: Vitals): string {
  const gpu = vitals.gpu;
  if (!gpu) return "Unavailable";
  const parts: string[] = [];
  if (gpu.mem_used_mb !== null && gpu.mem_total_mb !== null) {
    parts.push(`${(gpu.mem_used_mb / 1024).toFixed(1)} / ${(gpu.mem_total_mb / 1024).toFixed(1)} GB`);
  }
  if (gpu.power_w !== null) {
    parts.push(`${gpu.power_w.toFixed(1)} W`);
  }
  return parts.join(" · ");
}

export function cpuDetail(vitals: Vitals): string {
  const parts: string[] = [`${vitals.cpu.cores} threads`];
  if (vitals.cpu.freq_mhz !== null) {
    parts.push(`${(vitals.cpu.freq_mhz / 1000).toFixed(2)} GHz`);
  }
  return parts.join(" · ");
}
