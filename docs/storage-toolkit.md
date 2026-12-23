# Storage Toolkit

> **Untested:** these operations have not been tested on real drives.

Drive health, mirroring, and backups in `crates/daemon/src/storage.rs`. They work with any Linux block device (external USB HDDs/SSDs, NVMe, SATA, SD/MMC).

A scheduled job that fails is tried again after 10 minutes, then 20, 40 and so on up to 6 hours. A drive that is not plugged in does not count as a failure, and running a job by hand never waits.

Jobs are saved in `storage.json` in the Skysworth Labs data folder. If that file cannot be read, it is renamed to `storage.json.bad-<time>` instead of being overwritten.

1. **Drive Discovery & SMART Health:**
   - Enumerates `/sys/block/{sd*,nvme*,mmcblk*}`, `/proc/mounts` (decoding octal space escapes such as `\040`), USB `idVendor:idProduct`, rotational type (`SSD` vs `HDD`), and `statvfs` capacity.
   - Queries UDisks2 over D-Bus (`org.freedesktop.UDisks2.Drive.Ata` / `NVMe.Controller`) for SMART health, temperature, power cycles, and power-on hours without requiring root.
2. **Mount & Safe Eject:**
   - Mounts unmounted partitions via `udisksctl mount -b <dev> --no-user-interaction`.
   - Safely ejects external drives by unmounting all mounted partitions and powering off the USB bridge via `udisksctl power-off -b <dev> --no-user-interaction`.
3. **Folder Mirroring (`MirrorJob`):**
   - One-way incremental sync from a source directory to a target directory. Source and target must be full paths, and neither may lie inside the other.
   - A file is copied again when its size differs or its modification time differs by more than 2 seconds (exFAT/FAT32 granularity). Copies keep the source's modification time and permissions, go through a temporary file, and skip symlinks. If only the permissions of a file change later, its copy keeps the old ones; the folders inside the target follow the source, the target folder itself does not.
   - **Mount Safety Guard:** Paths under `/run/media/`, `/media/`, or `/mnt/` must be on a mounted drive, so an unplugged drive is never written to, or read as an empty source. A network share mounted inside one of them, such as `/mnt/nas`, can be a source, but not a target.
   - **The first run into a folder that already has files asks before it deletes or replaces any of them.** It stops before it changes anything and shows how many files and which. It goes ahead once you agree to exactly those files, and asks again if they are others by then.
   - After its first complete run, the job is written into `.skysworthlabs-mirror.json` in the target. From then on it replaces files at the same paths as the source without asking, including any you put there yourself later. A job that is not in that file asks before it replaces anything. A mirror from an earlier version has no such file yet: it keeps updating its files and only asks before it would delete some.
   - Jobs that only copy can share a target. One that also deletes asks whenever it would remove files while others are listed.
   - A run that would remove more than half of the mirror (and more than 10 files) also asks first, because that usually means the source is damaged or the wrong drive is mounted.
   - **Delete extra files (`delete_extra`)** removes everything in the target that the source does not have, including files you put there yourself after the first run. It is refused when the source is empty, also when that happens during a run, or when the target is `/`, your home folder, or a folder containing it. `SkysworthLabs-Backups` and `StrikeLabs-Backups` folders are kept, and so are the folders that a restore makes (see below).
   - A link in the target where a folder should be stops the run, so nothing is written outside the folder you chose. The target folder itself may be a link. This is no protection from another user who may write to the target and changes it during a run.
   - Files and folders that cannot be read are left out and named in the job's status. Copies the mirror already has of them are kept.
   - Supports manual **Sync Now** and background **Auto-sync** intervals in `skysworthlabsd`.
4. **Scheduled Backup & Restore (`BackupJob`):**
   - Supports `Manual`, `Hourly`, `Daily`, and `Weekly` snapshot schedules.
   - Writes a full copy to `<target>/SkysworthLabs-Backups/<job-id>/<timestamp>/` with a `manifest.json`. A snapshot that fails part way is removed.
   - Files that cannot be read are left out and named in the job's status, and the snapshot shows how many there were. If that is most of the source, the backup fails instead.
   - Snapshots in `StrikeLabs-Backups/` (the project's earlier name) are still listed, restored and never pruned. New ones go to `SkysworthLabs-Backups/`.
   - **Restore to new folder** puts a snapshot beside the source as `<source>-restored-<timestamp>` and changes nothing else.
   - **Restore in place** asks first, then puts the snapshot's files back into the source. The current version of every file it replaces is kept in `<source>-replaced-<timestamp>`, and files added since the snapshot stay.
   - Both folders are private to you. They go inside the source instead (`restored-<timestamp>`, `replaced-<timestamp>`) if beside it is another drive or a folder you may not write to, such as `/home`. The next backup then includes them, so move or delete them when you are done.
   - A job keeps its newest 5, 10 or 30 snapshots (`keep`), or all of them. Older ones are removed only after a new one is complete. One with more than twice as many files as the new snapshot is kept, in case the source lost files; you have to delete such a snapshot yourself. The last ones with a file or folder that cannot be read now also stay, until a new snapshot holds it again.
   - A job made before this setting existed keeps everything, so watch the free space on the target.
   - A backup is not started when it does not fit in the free space, or when the source is empty. Clones on Btrfs and XFS take no space and are not held back.
   - A snapshot without a `manifest.json` was cut off. It is not listed, and is removed before the job's next one.
   - Permissions are kept, and each snapshot folder is readable only by you. On drives without permissions (exFAT, FAT32) they are lost.
   - Symlinks and file ownership are not backed up.
