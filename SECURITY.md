# Security Policy

## Security Architecture

Skysworth Labs separates unprivileged peripheral/storage management from privileged laptop controls:

- **`skysworthlabsd`** runs as an unprivileged systemd user service and accesses Logitech `hidraw` devices via `uaccess` (`packaging/70-skysworthlabs.rules`).
- **`skysworthlabs-rootd`** runs via systemd socket activation (`/run/skysworthlabs/rootd.sock`) in a systemd sandbox: two capabilities (`CAP_NET_ADMIN` for `nft` and `ip`, `CAP_SYS_ADMIN` because the NVIDIA driver requires it), no home folders, a read-only file system apart from `/run/skysworthlabs` and the kernel's own files, no devices except the NVIDIA card, no internet sockets, and a system-call filter. `CAP_SYS_ADMIN` is a broad right, so the sandbox limits the damage of a bug but does not rule it out.
- **Caller Verification:** `skysworthlabs-rootd` verifies `SO_PEERCRED` caller UID against `/etc/skysworthlabs/rootd.json` and only executes strictly allowlisted hardware operations.
- **Reversibility:** When the service stops or restarts, it restores the saved power limits, hands the fans back to the firmware, removes its `nftables` table and routes, and resets the GPU settings.
- **Zero Telemetry:** Skysworth Labs makes no outbound network requests and collects no analytics or crash reports. Both services are started without the right to open internet sockets, so systemd enforces this. It calls system services such as `fwupdmgr`, which have their own network behaviour.

## What You Trust When Installing

- Any program running as your user can send commands to `skysworthlabsd`, and to `skysworthlabs-rootd` if you installed it. That includes blocking an app's network access and changing power, fan, and GPU settings.
- The udev rule gives the logged-in user access to every Logitech `hidraw` interface, so programs running as you can talk to, and read input reports from, Logitech keyboards and mice.
- `sudo ./install-root` installs a binary that you built in your own user account. Run it only on a checkout you trust.

## Reporting a Vulnerability

Because `skysworthlabs-rootd` and `install-root` operate with elevated privileges, please **do not** report security vulnerabilities in public GitHub issues.

Instead:

1. Use **GitHub Private Vulnerability Reporting** (under the repository's **Security** tab -> **Report a vulnerability**).
2. Include a clear description of the issue, reproduction steps, affected component (`skysworthlabs-rootd`, `install-root`, `skysworthlabsd`, `driver/`, or `app/`), and potential impact.

We will acknowledge receipt as quickly as possible and work with you on a fix and coordinated disclosure.
