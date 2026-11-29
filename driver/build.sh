#!/bin/sh
# Compile the patched fan driver for every installed kernel, as a normal user.
# Nothing is installed. Usage: driver/build.sh [work-directory]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
name=hp-wmi-fan-and-backlight-control-0.0.2
source=${SRC:-/usr/src/$name}
# While the patched driver is installed, the original is kept aside.
[ -n "${SRC:-}" ] || [ -f "$source/hp-wmi.c" ] || source=/var/lib/victuslabs/driver/$name
work=${1:-$(mktemp -d)}
mkdir -p "$work"
built=0
for kernel in /lib/modules/*/build; do
	[ -f "$kernel/include/config/auto.conf" ] || continue
	release=${kernel%/build}
	release=${release##*/}
	tree="$work/$release"
	rm -rf "$tree"
	mkdir -p "$tree"
	cp "$source/hp-wmi.c" "$source/Makefile" "$source/dkms.conf" "$tree/"
	sh "$here/apply-patch.sh" "$tree"
	llvm=
	if grep -qx 'CONFIG_CC_IS_CLANG=y' "$kernel/include/config/auto.conf"; then llvm=LLVM=1; fi
	echo "== $release $llvm"
	# $llvm is empty or one make variable, so it is deliberately unquoted.
	make -s -C "$kernel" M="$tree" $llvm modules >"$tree/build.log" 2>&1 || {
		cat "$tree/build.log" >&2
		exit 1
	}
	strings "$tree/hp-wmi.ko" | grep -q victuslabs_fan_targets || {
		echo "build.sh: the patched control is missing from $release" >&2
		exit 1
	}
	grep -iE 'warning' "$tree/build.log" || true
	echo "built $tree/hp-wmi.ko"
	built=$((built + 1))
done
[ "$built" -gt 0 ] || {
	echo "build.sh: no kernel headers found" >&2
	exit 1
}
