#!/bin/sh
# Switch the fan driver between the original 0.0.2 and Skysworth Labs 0.0.3.
# Usage: sudo driver/dkms.sh install | rollback
# The module parameter force_fan_control_support is never saved to disk.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
name=hp-wmi-fan-and-backlight-control
sources=${SRCROOT:-/usr/src}
old=$sources/$name-0.0.2
new=$sources/$name-0.0.3
# A kernel update builds and installs every source tree under /usr/src, so the
# version not in use must not stay there. The original is kept here meanwhile.
park=${PARKROOT:-/var/lib/victuslabs/driver}/$name-0.0.2
die() {
	echo "dkms.sh: $*" >&2
	exit 1
}
case ${1:-} in install | rollback) ;; *) die "usage: sudo driver/dkms.sh install | rollback" ;; esac
[ "$(id -u)" = 0 ] || die "run with sudo"
[ -f "$old/hp-wmi.c" ] || [ -f "$park/hp-wmi.c" ] || die "driver 0.0.2 is neither in $old nor in $park"

# Kernels either version is currently built or installed for.
kernels=$(dkms status -m "$name" | sed -n 's|^[^,]*, \([^,]*\), [^:]*: .*|\1|p' | sort -u)
[ -n "$kernels" ] || die "dkms knows no kernel for $name"

use() { # use <version> <other-version>, for every kernel
	for kernel in $kernels; do
		dkms uninstall "$name/$2" -k "$kernel" >/dev/null 2>&1 || true
		# Explicit: "set -e" does not apply while a caller tests the result.
		dkms install "$name/$1" -k "$kernel" --force || return 1
	done
}
forget_patched() {
	dkms remove "$name/0.0.3" --all >/dev/null 2>&1 || true
	rm -rf "$new"
}
restore_original() {
	if [ ! -f "$old/hp-wmi.c" ]; then
		rm -rf "$old"
		cp -a "$park" "$old"
	fi
	[ -n "$(dkms status -m "$name" -v 0.0.2)" ] || dkms add "$name/0.0.2"
	use 0.0.2 0.0.3
	forget_patched
}

if [ "$1" = rollback ]; then
	restore_original
	dkms status -m "$name"
	echo "Original driver installed. Load it with: sudo modprobe -r hp_wmi && sudo modprobe hp_wmi"
	exit 0
fi

command -v snapper >/dev/null && snapper -c root create -d "before Skysworth Labs driver 0.0.3"
# Installing over an earlier install starts from the original again.
if [ -d "$new" ] || [ ! -f "$old/hp-wmi.c" ]; then
	restore_original
fi

# Until the switch has worked, leave nothing a kernel update could install.
trap forget_patched EXIT
trap 'exit 130' INT TERM HUP
mkdir -p "$new"
cp -a "$old/." "$new/"
rm -rf "$new/.git"
sh "$here/apply-patch.sh" "$new"
dkms add "$name/0.0.3"
# Everything must build before the working driver is taken out.
for kernel in $kernels; do
	dkms build "$name/0.0.3" -k "$kernel"
done
mkdir -p "${park%/*}"
rm -rf "$park"
cp -a "$old" "$park"
if ! use 0.0.3 0.0.2; then
	echo "dkms.sh: install failed, putting 0.0.2 back" >&2
	trap - EXIT
	restore_original
	exit 1
fi
trap - EXIT
dkms remove "$name/0.0.2" --all
rm -rf "$old"
dkms status -m "$name"
echo "Patched driver installed. It is used after: sudo modprobe -r hp_wmi && sudo modprobe hp_wmi"
echo "The original is kept in $park; go back with: sudo driver/dkms.sh rollback"
