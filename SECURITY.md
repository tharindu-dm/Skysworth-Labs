# Security Policy

## Security Architecture

Strike Labs separates unprivileged peripheral/storage management from privileged laptop controls:

- **`strikelabsd`** runs as an unprivileged systemd user service and accesses Logitech `hidraw` devices via `uaccess` (`packaging/70-strikelabs.rules`).
- **`strikelabs-rootd`** runs via systemd socket activation (`/run/strikelabs/rootd.sock`) with hardened systemd sandboxing (`NoNewPrivileges=yes`, `ProtectHome=yes`, `ProtectSystem=strict`, `PrivateTmp=yes`, `CapabilityBoundingSet=CAP_NET_ADMIN CAP_SYS_RAWIO`).
- **Caller Verification:** `strikelabs-rootd` verifies `SO_PEERCRED` caller UID against `/etc/strikelabs/rootd.json` and only executes strictly allowlisted hardware operations.
- **Reversibility:** When the service stops or restarts, it restores the saved power limits, hands the fans back to the firmware, removes its `nftables` table and routes, and resets the GPU settings.
- **Zero Telemetry:** Strike Labs makes no outbound network requests and collects no analytics or crash reports. It calls system services such as `fwupdmgr`, which have their own network behaviour.

## What You Trust When Installing

- Any program running as your user can send commands to `strikelabsd`, and to `strikelabs-rootd` if you installed it. That includes blocking an app's network access and changing power, fan, and GPU settings.
- The udev rule gives the logged-in user access to every Logitech `hidraw` interface, so programs running as you can talk to, and read input reports from, Logitech keyboards and mice.
- `sudo ./install-root` installs a binary that you built in your own user account. Run it only on a checkout you trust.

## Reporting a Vulnerability

Because `strikelabs-rootd` and `install-root` operate with elevated privileges, please **do not** report security vulnerabilities in public GitHub issues.

Instead:

1. Use **GitHub Private Vulnerability Reporting** (under the repository's **Security** tab -> **Report a vulnerability**).
2. Include a clear description of the issue, reproduction steps, affected component (`strikelabs-rootd`, `install-root`, `strikelabsd`, `driver/`, or `app/`), and potential impact.

We will acknowledge receipt as quickly as possible and work with you on a fix and coordinated disclosure.
