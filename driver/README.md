# Fan driver patch (optional, experimental)

Skysworth Labs does not need this. Without it, the fan buttons use the kernel's standard `hwmon` control where the laptop offers one.

> **Warning.** This replaces a kernel module and has been tried on **one** laptop (HP Victus 15, board 8A4F). Firmware differs between boards. A fan setting that sticks may need a full power-off to clear. Use it at your own risk.

## What it changes

It adds `/sys/devices/platform/hp-wmi/victuslabs_fan_targets` (the name predates the project's rename), which sets both fan speeds in one firmware call. Writing `0 0` asks the firmware to take control again.

## Requirements

- The third-party DKMS driver `hp-wmi-fan-and-backlight-control`, version 0.0.2, already installed in `/usr/src`. The patch was written against commit `6368256` of <https://github.com/Batuhan4/hp-wmi-fan-and-backlight-control>.
- `dkms`, kernel headers, and `patch`.

## Use

```sh
driver/build.sh                  # compile for every installed kernel; installs nothing
sudo driver/dkms.sh install      # switch to the patched 0.0.3
sudo driver/dkms.sh rollback     # go back to 0.0.2
```

The original source is kept in `/var/lib/victuslabs/driver` while the patch is installed.

## Known problems

- The tested board refuses the "release" command (`0 0`).
- With `force_fan_control_support=Y`, writing `2` (automatic) to `pwm1_enable` reports an error on the tested board, although turning maximum fan off works. Leave the option off unless you are testing.

## Licence

GPL-2.0-or-later, matching `hp-wmi.c`. See [`../LICENSES/GPL-2.0-or-later.txt`](../LICENSES/GPL-2.0-or-later.txt).
