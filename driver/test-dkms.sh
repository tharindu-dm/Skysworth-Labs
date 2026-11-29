#!/bin/sh
# Tests dkms.sh with a stand-in dkms and a copy of the driver source. Needs no root.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
original=/usr/src/hp-wmi-fan-and-backlight-control-0.0.2
# While the patched driver is installed, the original is kept aside.
[ -f "$original/hp-wmi.c" ] || original=/var/lib/victuslabs/driver/${original##*/}
if [ ! -f "$original/hp-wmi.c" ]; then
	echo "dkms tests skipped: the driver source is not installed"
	exit 0
fi
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
failed=0
check() {
	what=$1
	shift
	"$@" >/dev/null 2>&1 || { echo "FAIL: $what"; failed=1; }
}
refused() { ! "$@"; }
name=hp-wmi-fan-and-backlight-control

mkdir -p "$root/stub" "$root/src/$name-0.0.2"
cp "$original/hp-wmi.c" "$original/Makefile" "$original/dkms.conf" "$root/src/$name-0.0.2/"
cat >"$root/stub/id" <<'STUB'
#!/bin/sh
echo 0
STUB
cat >"$root/stub/snapper" <<STUB
#!/bin/sh
echo "snapper \$*" >>"$root/log"
STUB
cat >"$root/stub/dkms" <<STUB
#!/bin/sh
if [ "\$1" = status ]; then
	case "\$*" in *'-v 0.0.2') [ ! -e "$root/removed" ] || exit 0 ;; esac
	echo "$name/0.0.2, 1.0-a, x86_64: installed"
	echo "$name/0.0.2, 2.0-b, x86_64: installed (Original modules exist)"
	exit 0
fi
echo "\$*" >>"$root/log"
[ "\$*" != "\${DKMS_FAIL:-}" ] || exit 1
case "\$*" in
"remove $name/0.0.2 --all") : >"$root/removed" ;;
"add $name/0.0.2") rm -f "$root/removed" ;;
esac
STUB
chmod +x "$root/stub/"*
run() { env PATH="$root/stub:$PATH" SRCROOT="$root/src" PARKROOT="$root/park" "$@"; }
parked="$root/park/$name-0.0.2"
# A kernel update installs every source tree it finds, so only one may be there.
only_tree() { [ "$(ls "$root/src")" = "$name-$1" ]; }
logged() { grep -qxF -- "$1" "$root/log"; }

: >"$root/log"
check "install succeeds" run sh "$here/dkms.sh" install
check "a snapshot comes first" sh -c "head -1 '$root/log' | grep -q '^snapper '"
check "the copy is patched" grep -q victuslabs_fan_targets "$root/src/$name-0.0.3/hp-wmi.c"
check "the original source is kept unchanged" cmp "$parked/hp-wmi.c" "$original/hp-wmi.c"
check "only the patched tree can be auto-installed" only_tree 0.0.3
check "dkms forgets 0.0.2" logged "remove $name/0.0.2 --all"
check "first kernel gets 0.0.3" logged "install $name/0.0.3 -k 1.0-a --force"
check "second kernel gets 0.0.3" logged "install $name/0.0.3 -k 2.0-b --force"

: >"$root/log"
check "installing again succeeds" run sh "$here/dkms.sh" install
check "still only the patched tree" only_tree 0.0.3

: >"$root/log"
check "rollback succeeds" run sh "$here/dkms.sh" rollback
check "rollback registers 0.0.2 again" logged "add $name/0.0.2"
check "rollback reinstalls 0.0.2" logged "install $name/0.0.2 -k 2.0-b --force"
check "only the original tree is left" only_tree 0.0.2
check "and it is unchanged" cmp "$root/src/$name-0.0.2/hp-wmi.c" "$original/hp-wmi.c"

: >"$root/log"
check "a failed install is reported" refused run DKMS_FAIL="install $name/0.0.3 -k 1.0-a --force" sh "$here/dkms.sh" install
check "after a failure the first kernel has 0.0.2 again" logged "install $name/0.0.2 -k 1.0-a --force"
check "after a failure the second kernel has 0.0.2 again" logged "install $name/0.0.2 -k 2.0-b --force"
check "a failed install leaves no patched tree" only_tree 0.0.2

: >"$root/log"
check "a failed build is reported" refused run DKMS_FAIL="build $name/0.0.3 -k 2.0-b" sh "$here/dkms.sh" install
check "a failed build removes no installed driver" refused grep -q "^uninstall $name/0.0.2" "$root/log"
check "a failed build leaves no patched tree" only_tree 0.0.2

check "the module option is never saved" refused grep -rq force_fan_control_support /etc/modprobe.d

[ "$failed" = 0 ] && echo "dkms tests passed"
exit "$failed"
