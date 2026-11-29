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
lib="$dest/usr/local/lib/strikelabs" units="$dest/etc/systemd/system" rules="$dest/etc/udev/rules.d"

oldlib="$dest/usr/local/lib/victuslabs" oldetc="$dest/etc/victuslabs" parked="$dest/var/lib/victuslabs/driver"
old_install() { # old_install <exit code of the old binary>
	mkdir -p "$rules" "$units" "$oldlib" "$oldetc" "$parked"
	cat >"$oldlib/victuslabs-rootd" <<STUB
#!/bin/sh
if [ -e "$units/victuslabs-rootd.service" ]; then state=files-present; else state=files-gone; fi
echo "\$* \$state" >>"$root/old-rootd.log"
exit $1
STUB
	chmod +x "$oldlib/victuslabs-rootd"
	echo old >"$oldetc/rootd.json"
	for f in "$units/victuslabs-rootd.service" "$units/victuslabs-rootd.socket" \
		"$rules/70-victuslabs.rules" "$rules/70-localhub.rules" "$parked/hp-wmi.c"; do
		echo old >"$f"
	done
	: >"$root/old-rootd.log"
}
old_gone() {
	for f in "$oldlib" "$oldetc" "$units/victuslabs-rootd.service" "$units/victuslabs-rootd.socket" \
		"$rules/70-victuslabs.rules" "$rules/70-localhub.rules"; do
		check "removed ${f#"$dest"}" absent "$f"
	done
}

old_install 1
check "install succeeds when the old restore fails" run install-root
check "the failed restore is reported" sh -c "grep -q 'restoring failed' '$root/install.log'"
old_gone

rm -rf "$dest"
old_install 0
check "install succeeds" run install-root
check "the old service hands the laptop back first" grep -qx -- '--restore --teardown files-present' "$root/old-rootd.log"
old_gone
check "the parked fan driver is untouched" grep -qx old "$parked/hp-wmi.c"
check "binary installed 0755" mode "$lib/strikelabs-rootd" 755
check "config installed 0644" mode "$dest/etc/strikelabs/rootd.json" 644
check "config names the user" [ "$(cat "$dest/etc/strikelabs/rootd.json" 2>/dev/null)" = '{"allowed_uid": 1234}' ]
check "service unit 0644" mode "$units/strikelabs-rootd.service" 644
check "socket unit 0644" mode "$units/strikelabs-rootd.socket" 644
check "socket belongs to the user's group" grep -qx 'SocketGroup=1235' "$units/strikelabs-rootd.socket"
check "socket is closed to others" grep -qx 'SocketMode=0660' "$units/strikelabs-rootd.socket"
check "no placeholder left" refused grep -rq '@GROUP@' "$dest/etc"
check "there are commands to run" grep -q '^Exec' "$units/strikelabs-rootd.service"
check "root only runs the installed binary" refused sh -c "grep '^Exec' '$units/strikelabs-rootd.service' | grep -qv '^Exec[A-Za-z]*=/usr/local/lib/strikelabs/strikelabs-rootd'"
check "nothing is writable by group or others" [ -z "$(find "$dest" -perm /022 2>/dev/null)" ]
check "new udev rule installed" cmp "$rules/70-strikelabs.rules" "$here/packaging/70-strikelabs.rules"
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
check "no Strike Labs file is left" [ -z "$(find "$dest" -name '*strikelabs*' -o -name rootd.json 2>/dev/null)" ]
check "removal twice is fine" run uninstall-root

[ "$failed" = 0 ] && echo "root install tests passed"
exit "$failed"
