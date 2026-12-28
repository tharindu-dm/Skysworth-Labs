#!/bin/sh
# Tests packaging/stage.sh and skysworthlabs-root-setup in a temporary folder. Needs no root.
set -eu
umask 022
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
failed=0
check() {
	what=$1
	shift
	"$@" >/dev/null 2>&1 || { echo "FAIL: $what"; failed=1; }
}
refused() { ! "$@"; }

rel="$root/rel" app="$root/app" dest="$root/dest"
mkdir -p "$rel" "$app"
for f in "$rel/skysworthlabsd" "$rel/skysworthlabs" "$rel/skysworthlabs-rootd" "$app/skysworthlabs-app" "$app/skysworthlabs-tray"; do
	printf '#!/bin/sh\necho "$*" >>"%s/rootd.log"\n' "$root" >"$f"
	chmod +x "$f"
done
stage() { RELEASE_DIR="$rel" APP_RELEASE_DIR="$app" sh "$here/stage.sh" "$dest"; }

check "stage succeeds" stage
check "the staged files are exactly the manifest" [ "$(cd "$dest" && find . -type f | sed 's|^\.||' | sort)" = "$(sort "$here/manifest.txt")" ]
check "nothing is writable by group or others" [ -z "$(find "$dest" -perm /022)" ]
check "units are not executable" [ -z "$(find "$dest/usr/lib/systemd" -type f -perm /111)" ]
check "no unit points at a home or /usr/local path" refused grep -rqE '%h|/usr/local|\.local' "$dest/usr/lib/systemd"
check "no placeholder is left" refused grep -rq '@GROUP@' "$dest/usr/lib/systemd"
check "the socket has no group until setup" refused grep -q '^SocketGroup' "$dest/usr/lib/systemd/system/skysworthlabs-rootd.socket"
check "the socket stays closed to others" grep -qx 'SocketMode=0660' "$dest/usr/lib/systemd/system/skysworthlabs-rootd.socket"
# Every program a unit, rule or menu entry starts must be in the package.
for exe in $(grep -rhoE '^(Exec[A-Za-z]*)=/[^ ]+' "$dest/usr/lib/systemd" "$dest/usr/share/applications" | sed 's/^[^=]*=//' | sort -u); do
	check "$exe is shipped" [ -x "$dest$exe" ]
done
check "root only runs the installed binary" refused sh -c "grep -h '^Exec' '$dest/usr/lib/systemd/system/skysworthlabs-rootd.service' | grep -qv '^Exec[A-Za-z]*=/usr/lib/skysworthlabs/skysworthlabs-rootd'"
check "the desktop entry names an installed icon" [ -f "$dest/usr/share/icons/hicolor/scalable/apps/skysworthlabs.svg" ]
check "staging refuses an unbuilt tree" refused env RELEASE_DIR="$root/none" APP_RELEASE_DIR="$app" sh "$here/stage.sh" "$root/other"

# Root setup, against the staged tree.
setup() { env DESTDIR="$dest" ROOTD_BIN="$dest/usr/lib/skysworthlabs/skysworthlabs-rootd" SUDO_UID=1234 SUDO_GID=1235 "$@" sh "$here/skysworthlabs-root-setup" ${ARGS:-} 2>"$root/setup.log"; }
etc="$dest/etc/skysworthlabs" dropin="$dest/etc/systemd/system/skysworthlabs-rootd.socket.d"
check "setup succeeds" setup
check "config names the user" [ "$(cat "$etc/rootd.json")" = '{"allowed_uid": 1234}' ]
check "the socket group is the user's" grep -qx 'SocketGroup=1235' "$dropin/group.conf"
check "setup twice is fine" setup
check "setup refuses root itself" refused setup SUDO_UID=0
check "setup refuses a SUDO_UID that is not a number" refused setup 'SUDO_UID=1; true'
check "setup refuses without SUDO_GID" refused setup SUDO_GID=
check "setup refuses without the package" refused setup ROOTD_BIN="$root/missing"
: >"$root/rootd.log"
ARGS=--remove
check "removal succeeds" setup
check "the laptop is handed back first" grep -qx -- '--restore --teardown' "$root/rootd.log"
check "the config is gone" [ ! -e "$etc/rootd.json" ]
check "the socket group is gone" [ ! -e "$dropin/group.conf" ]
check "removal twice is fine" setup
check "the package files stay after removal" [ -x "$dest/usr/lib/skysworthlabs/skysworthlabs-rootd" ]
# Removing the package turns the root service off by itself.
# A package script names real paths, so it runs from a copy that points into the test folder.
in_dest() { sed "s|/etc/|$dest/etc/|g; s|/usr/|$dest/usr/|g" "$1"; }
removal() { env DESTDIR="$dest" ROOTD_BIN="$dest/usr/lib/skysworthlabs/skysworthlabs-rootd" sh "$@"; }
in_dest "$here/arch/skysworthlabs.install" >"$root/arch.install"
ARGS=
check "setup before the package is removed" setup
check "removing the arch package succeeds" removal -c ". '$root/arch.install'; pre_remove"
check "removing the arch package turns the root service off" [ ! -e "$etc/rootd.json" ]
in_dest "$here/deb/prerm" >"$root/prerm"
sed -n '/^%preun$/,/^%postun$/{/^%/!p;}' "$here/rpm/skysworthlabs.spec" >"$root/preun.spec"
in_dest "$root/preun.spec" >"$root/preun"
check "setup before the upgrade" setup
check "a deb upgrade succeeds" removal "$root/prerm" upgrade
check "an rpm upgrade succeeds" removal "$root/preun" 1
check "upgrades keep the root service on" [ -f "$etc/rootd.json" ]
check "removing the deb succeeds" removal "$root/prerm" remove
check "removing the deb turns the root service off" [ ! -e "$etc/rootd.json" ]
check "setup before the rpm is removed" setup
check "removing the rpm succeeds" removal "$root/preun" 0
check "removing the rpm turns the root service off" [ ! -e "$etc/rootd.json" ]
# A source install is neither taken over nor turned off.
ARGS=
check "setup before a source install appears" setup
: >"$dest/etc/systemd/system/skysworthlabs-rootd.service"
check "setup refuses over a source install" refused setup
ARGS=--remove
check "removal beside a source install succeeds" setup
check "removal leaves a source install on" [ -f "$etc/rootd.json" ]
rm "$dest/etc/systemd/system/skysworthlabs-rootd.service"
check "removal once the source install is gone" setup
ARGS=--bogus
check "an unknown option is refused" refused setup
if [ "$(id -u)" != 0 ]; then
	check "setup needs root outside a test folder" refused env -u DESTDIR SUDO_UID=1234 SUDO_GID=1235 sh "$here/skysworthlabs-root-setup"
fi

# The package definitions must agree with the staged files and with each other.
spec="$here/rpm/skysworthlabs.spec"
files=$(sed -n '/^%files/,$p' "$spec" | sed '1d; s/^%license //' | grep '^/')
for path in $(cat "$here/manifest.txt"); do
	listed=
	for pattern in $files; do
		# shellcheck disable=SC2254
		case $path in $pattern) listed=1 ;; esac
	done
	check "the rpm lists $path" [ -n "$listed" ]
done
for pattern in $files; do
	found=
	for path in $(cat "$here/manifest.txt"); do
		# shellcheck disable=SC2254
		case $path in $pattern) found=1 ;; esac
	done
	check "the rpm entry $pattern is shipped" [ -n "$found" ]
done
cargo_version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../Cargo.toml" | head -1)
check "PKGBUILD version" grep -qx "pkgver=$cargo_version" "$here/arch/PKGBUILD"
check "deb version" grep -qx "Version: $cargo_version" "$here/deb/control"
check "rpm version" grep -qx "Version:        $cargo_version" "$spec"
check "rpm source name" grep -q "git archive --prefix=skysworthlabs-$cargo_version/" "$spec"

# The deb builder, with a stand-in for dpkg-deb that looks at what it is given.
mkdir -p "$root/bin" "$root/debout"
cat >"$root/bin/dpkg-deb" <<STUB
#!/bin/sh
tree=\$3
[ -f "\$tree/DEBIAN/control" ] && [ -x "\$tree/DEBIAN/postinst" ] && [ -x "\$tree/DEBIAN/prerm" ] && [ -x "\$tree/usr/bin/skysworthlabsd" ] || exit 1
grep -q '^Installed-Size: ' "\$tree/DEBIAN/control" || exit 1
echo "\$*" >"$root/dpkg.log"
STUB
chmod +x "$root/bin/dpkg-deb"
check "the deb builder runs" env PATH="$root/bin:$PATH" RELEASE_DIR="$rel" APP_RELEASE_DIR="$app" sh "$here/deb/build.sh" "$root/debout"
check "the deb is named from the control file" grep -q "skysworthlabs_${cargo_version}_amd64.deb" "$root/dpkg.log"
# A PATH with only what the builder uses before it looks for dpkg-deb, wherever the real one lives.
mkdir -p "$root/nodpkg"
ln -s "$(command -v dirname)" "$root/nodpkg/dirname"
check "the deb builder refuses without dpkg-deb" refused env PATH="$root/nodpkg" "$(command -v sh)" "$here/deb/build.sh" "$root/debout"
check "the deb builder says that dpkg-deb is missing" sh -c "env PATH='$root/nodpkg' '$(command -v sh)' '$here/deb/build.sh' '$root/debout' 2>&1 | grep -q 'dpkg-deb is missing'"

# Lower is better, 4.0 at most. Older versions of systemd cannot judge a file.
if systemd-analyze --help 2>/dev/null | grep -q -- --offline; then
	check "the root service stays well sandboxed" systemd-analyze security --offline=true --threshold=40 "$here/skysworthlabs-rootd.service"
fi

[ "$failed" = 0 ] && echo "package layout tests passed"
exit "$failed"
