<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import Confirm from "../ui/Confirm.svelte";
  import { storage as ask } from "./daemon";
  import { explain, reviewAction, reviewRest } from "./storage";
  import { formatTemp } from "./temp";
  import { getTempUnit } from "./temp.svelte";
  import type { BackupSchedule, StorageCommand, StorageView } from "./types";
  import Untested from "../ui/Untested.svelte";

  let now = $state<StorageView | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  /** The question on screen, as `<action>:<id>`. */
  let asking = $state<string | null>(null);
  /** The backup job whose snapshots are all listed. */
  let listing = $state<string | null>(null);
  const unit = $derived(getTempUnit());

  // Mirror form
  let mirrorName = $state("");
  let mirrorSource = $state("~/Documents");
  let mirrorTarget = $state("");
  let mirrorDelete = $state(false);
  let mirrorAuto = $state(true);
  let mirrorInterval = $state(15);

  // Backup form
  let backupName = $state("");
  let backupSource = $state("~/Documents");
  let backupTarget = $state("");
  let backupSchedule = $state<BackupSchedule>("daily");
  let backupKeep = $state<number | null>(10);

  async function run(cmd: StorageCommand) {
    if (busy) return;
    busy = true;
    try {
      now = await ask(cmd);
      error = null;
    } catch (e) {
      error = explain(String(e));
    } finally {
      busy = false;
    }
  }

  function formatBytes(bytes: number): string {
    if (bytes >= 1_000_000_000_000) return `${(bytes / 1_000_000_000_000).toFixed(2)} TB`;
    if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(1)} GB`;
    if (bytes >= 1_000_000) return `${(bytes / 1_000_000).toFixed(1)} MB`;
    return `${bytes} B`;
  }

  function formatEpoch(sec: number | null): string {
    if (!sec) return "Never";
    return new Date(sec * 1000).toLocaleString();
  }

  function useMount(mountPoint: string) {
    const clean = mountPoint.replace(/\/+$/, "");
    mirrorTarget = `${clean}/SkysworthLabs-Mirror`;
    backupTarget = clean;
  }

  async function addMirror(e: SubmitEvent) {
    e.preventDefault();
    await run({
      cmd: "add_mirror_job",
      name: mirrorName,
      source: mirrorSource,
      target: mirrorTarget,
      delete_extra: mirrorDelete,
      auto_sync: mirrorAuto,
      interval_mins: Number(mirrorInterval) || 15,
    });
    if (!error) mirrorName = "";
  }

  async function addBackup(e: SubmitEvent) {
    e.preventDefault();
    await run({
      cmd: "add_backup_job",
      name: backupName,
      source: backupSource,
      target: backupTarget,
      schedule: backupSchedule,
      keep: backupKeep,
    });
    if (!error) backupName = "";
  }

  const restore = (job_id: string, snapshot_id: string, overwrite: boolean): StorageCommand => ({
    cmd: "restore_snapshot",
    job_id,
    snapshot_id,
    destination: null,
    overwrite,
  });

  /** Runs what a question was about, and closes the question. */
  async function confirmed(cmd: StorageCommand) {
    await run(cmd);
    asking = null;
  }

  onMount(() => {
    void run({ cmd: "storage" });
  });
</script>

<Untested>Mirroring, backups, restore and eject have not been tested on real drives. Keep another copy of anything you care about.</Untested>
{#if error}<p class="banner" role="alert">{error}</p>{/if}
{#if !now}
  {#if !error}<p class="empty">Scanning drives and backup jobs…</p>{/if}
{:else}
  <div class="grid">
    <div class="wide">
      <Card>
        <div class="row-head">
          <h2>Connected Drives</h2>
          <button disabled={busy} onclick={() => run({ cmd: "storage" })}>Rescan</button>
        </div>
        {#if now.drives.length === 0}
          <p class="dim">No drives detected.</p>
        {:else}
          <ul class="drive-list">
            {#each now.drives as drive (drive.name)}
              <li class="drive-card">
                <div class="drive-top">
                  <div>
                    <strong>{drive.model}</strong>
                    <span class="sub">
                      {drive.external ? "External" : "Internal"} · {drive.transport} {drive.kind} · {drive.dev_path} · {drive.size_gb} GB
                      {#if drive.usb_id}· USB {drive.usb_id}{/if}
                    </span>
                  </div>
                  <div class="drive-meta">
                    {#if drive.temp_c !== null}<span>{formatTemp(drive.temp_c, unit)}</span>{/if}
                    {#if drive.health}
                      <span class:warn={drive.health !== "Healthy"}>{drive.health}</span>
                    {/if}
                    {#if drive.power_cycles !== null}<span>{drive.power_cycles.toLocaleString()} cycles</span>{/if}
                    {#if drive.power_on_hours !== null}<span>{drive.power_on_hours.toLocaleString()} hrs</span>{/if}
                    {#if drive.external}
                      <button disabled={busy} onclick={() => run({ cmd: "eject_drive", name: drive.name })}>
                        Safe Eject
                      </button>
                    {/if}
                  </div>
                </div>
                {#if drive.partitions.length > 0}
                  <ul class="part-list">
                    {#each drive.partitions as p (p.dev_path)}
                      <li>
                        <div class="part-info">
                          <span>{p.dev_path} {p.fs_type ? `(${p.fs_type})` : ""}</span>
                          {#if p.mount_point}
                            <span class="sub">{p.mount_point} · {formatBytes(p.used_bytes)} / {formatBytes(p.total_bytes)}</span>
                          {:else}
                            <span class="sub">Not mounted · {formatBytes(p.total_bytes)}</span>
                          {/if}
                        </div>
                        <div class="part-actions">
                          {#if p.mount_point}
                            {@const mp = p.mount_point}
                            <button disabled={busy} onclick={() => useMount(mp)}>Use as Target</button>
                          {:else}
                            <button disabled={busy} onclick={() => run({ cmd: "mount_partition", dev_path: p.dev_path })}>
                              Mount
                            </button>
                          {/if}
                        </div>
                      </li>
                    {/each}
                  </ul>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </Card>
    </div>

    <Card>
      <h2>Folder Mirror</h2>
      <p class="dim">One-way folder sync with exFAT timestamp tolerance and unmounted-drive protection.</p>
      <form class="form" onsubmit={addMirror}>
        <label>Name <input type="text" placeholder="Documents Mirror" bind:value={mirrorName} /></label>
        <label>Source folder <input type="text" required bind:value={mirrorSource} /></label>
        <label>Target folder <input type="text" required placeholder="/run/media/.../Mirror" bind:value={mirrorTarget} /></label>
        <div class="checks">
          <label class="check"><input type="checkbox" bind:checked={mirrorDelete} /> Delete files in the target that the source does not have</label>
          <label class="check">
            <input type="checkbox" bind:checked={mirrorAuto} /> Auto-sync every
            <input class="mins" type="number" min="1" max="1440" bind:value={mirrorInterval} /> min
          </label>
        </div>
        <button class="primary" type="submit" disabled={busy}>Add Mirror</button>
      </form>

      {#if now.mirrors.length > 0}
        <ul class="jobs">
          {#each now.mirrors as m (m.id)}
            <li>
              <div class="job-head">
                <strong>{m.name}</strong>
                <div class="job-actions">
                  <button disabled={busy} onclick={() => run({ cmd: "run_mirror_job", id: m.id })}>Sync Now</button>
                  <button disabled={busy} onclick={() => (asking = `remove:${m.id}`)}>Remove</button>
                </div>
              </div>
              {#if asking === `remove:${m.id}`}
                <Confirm action="Remove mirror" {busy} onno={() => (asking = null)}
                  onyes={() => confirmed({ cmd: "remove_mirror_job", id: m.id })}>
                  Syncing stops. The files in both folders stay where they are.
                </Confirm>
              {/if}
              {#if m.review}
                {@const review = m.review}
                <div class="review" role="status">
                  <p>Nothing was changed. These files are in {m.target} now, and syncing would not keep them:</p>
                  <ul>
                    {#each review.examples as path}<li>{path}</li>{/each}
                    {#if reviewRest(review) > 0}<li>and {reviewRest(review).toLocaleString("en")} more</li>{/if}
                  </ul>
                  <button class="danger" disabled={busy}
                    onclick={() => run({ cmd: "run_mirror_job", id: m.id, accept: $state.snapshot(review) })}>
                    {reviewAction(review)}
                  </button>
                </div>
              {/if}
              <span class="sub">{m.source} → {m.target}</span>
              <span class="sub">{m.last_status} · Last run: {formatEpoch(m.last_run_epoch)}{#if m.auto_sync && m.backoff?.failures}{" "}· Next try: {formatEpoch(m.backoff.until_epoch)}{/if}</span>
            </li>
          {/each}
        </ul>
      {/if}
    </Card>

    <Card>
      <h2>Backup & Restore</h2>
      <p class="dim">Scheduled point-in-time folder snapshots stored on any mounted drive.</p>
      <form class="form" onsubmit={addBackup}>
        <label>Name <input type="text" placeholder="Documents Backup" bind:value={backupName} /></label>
        <label>Source folder <input type="text" required bind:value={backupSource} /></label>
        <label>Backup drive folder <input type="text" required placeholder="/run/media/..." bind:value={backupTarget} /></label>
        <label>
          Schedule
          <select bind:value={backupSchedule}>
            <option value="manual">Manual only</option>
            <option value="hourly">Hourly</option>
            <option value="daily">Daily</option>
            <option value="weekly">Weekly</option>
          </select>
        </label>
        <label>
          Keep
          <select bind:value={backupKeep}>
            <option value={5}>The newest 5 snapshots</option>
            <option value={10}>The newest 10 snapshots</option>
            <option value={30}>The newest 30 snapshots</option>
            <option value={null}>Every snapshot (fills the drive over time)</option>
          </select>
        </label>
        <button class="primary" type="submit" disabled={busy}>Add Backup Job</button>
      </form>

      {#if now.backups.length > 0}
        <ul class="jobs">
          {#each now.backups as b (b.id)}
            <li>
              <div class="job-head">
                <strong>{b.name} ({b.schedule})</strong>
                <div class="job-actions">
                  <button disabled={busy} onclick={() => run({ cmd: "run_backup_job", id: b.id })}>Back Up Now</button>
                  <button disabled={busy} onclick={() => (asking = `remove:${b.id}`)}>Remove</button>
                </div>
              </div>
              {#if asking === `remove:${b.id}`}
                <Confirm action="Remove backup job" {busy} onno={() => (asking = null)}
                  onyes={() => confirmed({ cmd: "remove_backup_job", id: b.id })}>
                  Its {b.snapshots.length} snapshots stay in {b.target}, but this page will no longer list or
                  restore them.
                </Confirm>
              {/if}
              <span class="sub">{b.source} → {b.target} · {b.keep ? `Keeps the newest ${b.keep}` : "Keeps every snapshot"}</span>
              <span class="sub">{b.last_status} · Last run: {formatEpoch(b.last_run_epoch)}{#if b.schedule !== "manual" && b.backoff?.failures}{" "}· Next try: {formatEpoch(b.backoff.until_epoch)}{/if}</span>
              {#if b.snapshots.length > 0}
                <ul class="snaps">
                  {#each listing === b.id ? b.snapshots : b.snapshots.slice(0, 5) as s (s.id)}
                    <li>
                      <span class="sub">{formatEpoch(s.created_epoch)} · {s.file_count} files ({formatBytes(s.total_bytes)}){s.left_out ? ` · ${s.left_out} could not be read` : ""}</span>
                      <span class="job-actions">
                        <button disabled={busy} title="Puts the files in a new folder near {b.source} and changes nothing else"
                          onclick={() => run(restore(b.id, s.id, false))}>Restore to new folder</button>
                        <button disabled={busy} onclick={() => (asking = `restore:${b.id}:${s.id}`)}>Restore in place</button>
                      </span>
                      {#if asking === `restore:${b.id}:${s.id}`}
                        <Confirm action="Replace current files" {busy} onno={() => (asking = null)}
                          onyes={() => confirmed(restore(b.id, s.id, true))}>
                          Files in {b.source} go back to how they were on {formatEpoch(s.created_epoch)}. The current
                          version of each replaced file is kept in a new folder near it. Files added since then stay.
                        </Confirm>
                      {/if}
                    </li>
                  {/each}
                  {#if b.snapshots.length > 5 && listing !== b.id}
                    <li><button onclick={() => (listing = b.id)}>Show all {b.snapshots.length}</button></li>
                  {/if}
                </ul>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </Card>
  </div>
{/if}

<style>
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 340px), 1fr)); gap: 14px; padding: 0 24px 24px; }
  .wide { grid-column: 1 / -1; }
  .row-head { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px; margin-bottom: 12px; }
  h2 { margin: 0 0 8px; font-size: 15px; }
  .row-head h2 { margin: 0; }
  .drive-list, .part-list, .jobs, .snaps { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 10px; }
  .drive-card { border: 1px solid var(--line); border-radius: var(--radius); padding: 12px; display: flex; flex-direction: column; gap: 10px; background: var(--panel); }
  .drive-top { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 10px; }
  .drive-top > div:first-child { display: flex; flex-direction: column; min-width: 0; }
  .drive-meta { display: flex; align-items: center; flex-wrap: wrap; gap: 8px 12px; font-size: 12px; color: var(--dim); }
  .part-list li { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px 10px; padding-top: 8px; border-top: 1px solid rgba(255, 255, 255, 0.05); }
  .part-info { display: flex; flex-direction: column; font-size: 13px; min-width: 0; overflow-wrap: anywhere; }
  .form { display: flex; flex-direction: column; gap: 10px; margin: 12px 0; }
  .form label { display: flex; flex-direction: column; gap: 4px; font-size: 12px; color: var(--dim); }
  .form input[type="text"], .form select { width: 100%; min-width: 0; background: var(--bg); border: 1px solid var(--line); border-radius: var(--radius); padding: 7px 10px; color: var(--text); }
  .checks { display: flex; flex-direction: column; gap: 6px; }
  .form label.check { flex-direction: row; flex-wrap: wrap; align-items: center; gap: 8px; color: var(--text); }
  .mins { width: 64px; background: var(--bg); border: 1px solid var(--line); border-radius: var(--radius); padding: 3px 6px; color: var(--text); }
  .jobs { margin-top: 14px; border-top: 1px solid var(--line); padding-top: 12px; }
  .jobs > li { display: flex; flex-direction: column; gap: 4px; padding-bottom: 10px; border-bottom: 1px solid rgba(255, 255, 255, 0.05); }
  .job-head { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px; }
  .job-actions { display: flex; flex-wrap: wrap; gap: 6px; }
  .snaps { margin-top: 6px; padding-left: 10px; border-left: 2px solid var(--line); }
  .snaps li { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px; }
  .sub, .dim { font-size: 12px; color: var(--dim); overflow-wrap: anywhere; }
  .warn { color: var(--warn); }
  .review { display: flex; flex-direction: column; align-items: flex-start; gap: 8px; padding: 10px 12px; border: 1px solid var(--warn); border-radius: var(--radius); font-size: 13px; overflow-wrap: anywhere; }
  .review p, .review ul { margin: 0; }
  .review ul { padding-left: 18px; color: var(--dim); }
  .danger { border-color: var(--warn); color: var(--warn); }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
