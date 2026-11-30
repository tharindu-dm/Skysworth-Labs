import { invoke } from "@tauri-apps/api/core";
import { latestOnly } from "./live";
import type {
  Command,
  Gear,
  GearCommand,
  HeadsetCommand,
  HeadsetView,
  LaptopCommand,
  NetworkCommand,
  NetworkView,
  OverclockCommand,
  OverclockView,
  Performance,
  Preview,
  SettingsCommand,
  SettingsView,
  State,
  StorageCommand,
  StorageView,
  Vitals,
  VitalsCommand,
} from "./types";

/** Sends one command to skysworthlabsd; rejects with a readable message. */
export function send(command: Exclude<Command, Preview>): Promise<State> {
  return invoke<State>("daemon", { command });
}

/** The laptop page's requests, which all answer with fresh readings. */
export async function performance(command: LaptopCommand): Promise<Performance> {
  return (await invoke<{ performance: Performance }>("hub", { command })).performance;
}

/** The network page's requests, which all answer with the whole view. */
export async function network(command: NetworkCommand): Promise<NetworkView> {
  return (await invoke<{ network: NetworkView }>("hub", { command })).network;
}

/** Live system telemetry for the Vitals page. */
export async function vitals(command: VitalsCommand): Promise<Vitals> {
  return (await invoke<{ vitals: Vitals }>("hub", { command })).vitals;
}

/** Connected hardware inventory for the My Gear page. */
export async function gear(command: GearCommand): Promise<Gear> {
  return (await invoke<{ gear: Gear }>("hub", { command })).gear;
}

/** Soundcore Space Q45 (A3040) headset state and ambient sound control. */
export async function headset(command: HeadsetCommand): Promise<HeadsetView> {
  return (await invoke<{ headset: HeadsetView }>("hub", { command })).headset;
}

/** GPU/CPU overclocking and telemetry. */
export async function overclock(command: OverclockCommand): Promise<OverclockView> {
  return (await invoke<{ overclock: OverclockView }>("hub", { command })).overclock;
}

/** System settings, battery health, and firmware updates. */
export async function settings(command: SettingsCommand): Promise<SettingsView> {
  return (await invoke<{ settings: SettingsView }>("hub", { command })).settings;
}

/** External/internal drive management, folder mirroring, and scheduled backups. */
export async function storage(command: StorageCommand): Promise<StorageView> {
  return (await invoke<{ storage: StorageView }>("hub", { command })).storage;
}

/** Live lighting: newest wins, in order, without blocking the window. */
export const preview = latestOnly<Preview>((command) => invoke("daemon", { command }), 60);
