# Laptop Controls, Vitals & `skysworthlabs-rootd`

## Performance & Power (`crates/daemon/src/performance.rs`, `crates/rootd/src/power.rs`)

- **Power Profiles:** Reads and switches `Balanced` / `Performance` via `net.hadess.PowerProfiles` (`power-profiles-daemon`).
- **Cool Mode (25 W RAPL Cap):** On Intel systems exposing `/sys/class/powercap/intel-rapl:0`, `skysworthlabs-rootd` backs up original PL1/PL2 limits and applies a 25 W cap (short-term 60 W), each only where it is lower than the original, restoring originals on disable, service stop, or restart.
- **Fan Control:** Switches `pwm1_enable` between `Auto` and `Max` for the kernel drivers `hp`, `asus`, `thinkpad`, `acer` and `dell_smm` (Dell: `Auto` only, its driver has no full speed setting). The names and values are in `FAN_CHIPS` (`crates/common/src/root.rs`), taken from the kernel source; only `hp` has been tested on hardware. ThinkPads also need `thinkpad_acpi` loaded with `fan_control=1`. Desktop boards and Legion laptops show fan speeds only. When the service starts or stops it returns the fans to `Auto` only if it had set `Max` itself.

- **If a control stops working after an update:** the service's sandbox may block something your hardware's driver needs. `journalctl -u skysworthlabs-rootd` shows the error. To try without one of the limits, run `sudo systemctl edit skysworthlabs-rootd`, add for example `[Service]` and `DevicePolicy=auto`, and please report which one it was.

## Per-App Network Center (`crates/rootd/src/network.rs`)

- Uses `nftables` + cgroup v2 (`app.slice`) matching to route selected applications over Ethernet or Wi-Fi, block apps, and measure per-app upload/download byte counters.
- Automatically pauses interface pinning while a VPN or tunnel carries IPv4 or IPv6 internet traffic, or while that cannot be ruled out. Block rules and traffic counters stay on.
- App blocking is a convenience, not a security boundary: an app can reach the network for about a second after it starts, and a program that wants to can leave its group.

## Vitals & Storage Health (`crates/daemon/src/vitals.rs`)

- **CPU / GPU / Memory:** `/proc/stat`, `/proc/meminfo`, `coretemp` hwmon, and `nvidia-smi` telemetry.
- **Drives:** Detects `SSD` vs `HDD` (`queue/rotational`), `TRIM` support (`queue/discard_max_bytes`), SMART health, wear percentage, power cycles, power-on hours, total data written, unsafe shutdowns, and media errors via UDisks2.

## Overclocking & Settings (`crates/daemon/src/overclock.rs`, `crates/daemon/src/settings.rs`)

- **NVIDIA tuning:** The daemon reads clocks and limits through NVML (`libnvidia-ml.so.1`). Clock offsets, power limit, and clock locks are set by `skysworthlabs-rootd` (`crates/rootd/src/gpu.rs`), within fixed bounds, on the first GPU only. Setting them has not been verified on hardware: the service's `CapabilityBoundingSet` may be too narrow for the driver to accept writes.
- **Applying and undoing:** Values outside the limits are refused. Each setting is read back, and if one fails the others are put back. If that fails too, the error names what is stuck, and no new tuning is accepted until **Undo GPU Changes** has worked. The settings from before the first change are kept in `/run/skysworthlabs/gpu.json` and return on **Undo GPU Changes** and when the service starts or stops. A GPU that was not changed here is left alone. Drivers do not report clock locks, so a lock cannot be verified. Undoing removes a lock made here. A lock that another program made stays, unless it was replaced by one made here; then it cannot be brought back.
- **Known limits:** The driver forgets these settings when it unloads, which can happen on hybrid laptops when nothing uses the GPU and persistence mode is off.
- **System Info:** Battery health (`energy_full` vs `energy_full_design`, cycle count), active `sched-ext` scheduler, and `fwupdmgr` firmware update checks.
