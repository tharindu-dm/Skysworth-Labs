#!/bin/sh
# Tests install-root and uninstall-root inside a temporary DESTDIR. Needs no root.
set -eu
umask 022
here=$(cd "$(dirname "$0")/.." && pwd)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
failed=0
check() {
	what=$1
	shift
	"$@" >/dev/null 2>&1 || { echo "FAIL: $what"; failed=1; }
}
refused() { ! "$@"; }
absent() { [ ! -e "$1" ]; }
mode() { [ "$(stat -c %a "$1")" = "$2" ]; }

cat >"$root/fake-rootd" <<STUB
#!/bin/sh
echo "\$*" >>"$root/rootd.log"
STUB
chmod +x "$root/fake-rootd"
dest="$root/dest"
run() { # run <script> [VAR=value...]
	script=$1
	shift
	env DESTDIR="$dest" ROOTD_BIN="$root/fake-rootd" SUDO_UID=1234 SUDO_GID=1235 "$@" sh "$here/$script" 2>"$root/install.log"
}
lib="$dest/usr/local/lib/skysworthlabs" units="$dest/etc/systemd/system" rules="$dest/etc/udev/rules.d"

parked="$dest/var/lib/victuslabs/driver"
old_install() { # old_install <name> <exit code of the old binary>
	oldlib="$dest/usr/local/lib/$1" oldetc="$dest/etc/$1"
	mkdir -p "$rules" "$units" "$oldlib" "$oldetc" "$parked"
	cat >"$oldlib/$1-rootd" <<STUB
#!/bin/sh
if [ -e "$units/$1-rootd.service" ]; then state=files-present; else state=files-gone; fi
echo "\$* \$state" >>"$root/old-rootd.log"
exit $2
STUB
	chmod +x "$oldlib/$1-rootd"
	echo old >"$oldetc/rootd.json"
	for f in "$units/$1-rootd.service" "$units/$1-rootd.socket" "$rules/70-$1.rules" "$parked/hp-wmi.c"; do
		echo old >"$f"
	done
	: >"$root/old-rootd.log"
}
old_gone() { # old_gone <name>
	for f in "$dest/usr/local/lib/$1" "$dest/etc/$1" "$units/$1-rootd.service" \
		"$units/$1-rootd.socket" "$rules/70-$1.rules"; do
		check "removed ${f#"$dest"}" absent "$f"
	done
}

for name in strikelabs victuslabs; do
	rm -rf "$dest"
	old_install "$name" 1
	check "$name: install succeeds when the old restore fails" run install-root
	check "$name: the failed restore is reported" sh -c "grep -q 'restoring failed' '$root/install.log'"
	old_gone "$name"

	rm -rf "$dest"
	old_install "$name" 0
	check "$name: install succeeds" run install-root
	check "$name: the old service hands the laptop back first" grep -qx -- '--restore --teardown files-present' "$root/old-rootd.log"
	old_gone "$name"
	check "$name: the parked fan driver is untouched" grep -qx old "$parked/hp-wmi.c"
done
rm -rf "$dest"
mkdir -p "$rules"
echo old >"$rules/70-localhub.rules"
check "install over a LocalHub rule succeeds" run install-root
check "the LocalHub rule is removed" absent "$rules/70-localhub.rules"
check "binary installed 0755" mode "$lib/skysworthlabs-rootd" 755
check "config installed 0644" mode "$dest/etc/skysworthlabs/rootd.json" 644
check "config names the user" [ "$(cat "$dest/etc/skysworthlabs/rootd.json" 2>/dev/null)" = '{"allowed_uid": 1234}' ]
check "service unit 0644" mode "$units/skysworthlabs-rootd.service" 644
check "socket unit 0644" mode "$units/skysworthlabs-rootd.socket" 644
check "socket belongs to the user's group" grep -qx 'SocketGroup=1235' "$units/skysworthlabs-rootd.socket"
check "socket is closed to others" grep -qx 'SocketMode=0660' "$units/skysworthlabs-rootd.socket"
check "no placeholder left" refused grep -rq '@GROUP@' "$dest/etc"
check "there are commands to run" grep -q '^Exec' "$units/skysworthlabs-rootd.service"
check "root only runs the installed binary" refused sh -c "grep '^Exec' '$units/skysworthlabs-rootd.service' | grep -qv '^Exec[A-Za-z]*=/usr/local/lib/skysworthlabs/skysworthlabs-rootd'"
check "nothing is writable by group or others" [ -z "$(find "$dest" -perm /022 2>/dev/null)" ]
check "new udev rule installed" cmp "$rules/70-skysworthlabs.rules" "$here/packaging/70-skysworthlabs.rules"
check "the udev rule grants Logitech devices only" refused sh -c "grep '^ACTION' '$rules/70-skysworthlabs.rules' | grep -qvi '046d'"
check "reinstall succeeds" run install-root
check "reinstall has nothing old to report" refused grep -q . "$root/install.log"

rm -rf "$dest"
check "a machine without the old service is fine" run install-root
rm -rf "$dest"
check "refuses without SUDO_UID" refused run install-root SUDO_UID=
check "refuses to serve root itself" refused run install-root SUDO_UID=0
check "refuses a SUDO_UID that is not a number" refused run install-root 'SUDO_UID=1; true'
check "refuses without SUDO_GID" refused run install-root SUDO_GID=
check "refuses when nothing is built" refused run install-root ROOTD_BIN="$root/missing"
check "a refusal installs nothing" absent "$dest"
if [ "$(id -u)" != 0 ]; then
	check "refuses without root outside a test folder" refused env -u DESTDIR SUDO_UID=1234 SUDO_GID=1235 sh "$here/install-root"
	check "removal also needs root" refused env -u DESTDIR sh "$here/uninstall-root"
fi

check "install again" run install-root
: >"$root/rootd.log"
check "removal succeeds" run uninstall-root
check "fans and network are restored before removal" grep -qx -- '--restore --teardown' "$root/rootd.log"
check "no Skysworth Labs file is left" [ -z "$(find "$dest" -name '*skysworthlabs*' -o -name rootd.json 2>/dev/null)" ]
check "removal twice is fine" run uninstall-root

# A restore that fails must not leave the files behind, and a missing binary is no obstacle.
check "install for a failing restore" run install-root
printf '#!/bin/sh\nexit 1\n' >"$lib/skysworthlabs-rootd"
check "removal succeeds when the restore fails" run uninstall-root
check "the failed restore is reported" sh -c "grep -q 'restoring failed' '$root/install.log'"
check "files are removed anyway" [ -z "$(find "$dest" -name '*skysworthlabs*' -o -name rootd.json 2>/dev/null)" ]
check "install for a missing binary" run install-root
rm -f "$lib/skysworthlabs-rootd"
check "removal succeeds without the binary" run uninstall-root
check "the units are removed without the binary" absent "$units/skysworthlabs-rootd.service"

[ "$failed" = 0 ] && echo "root install tests passed"
exit "$failed"
