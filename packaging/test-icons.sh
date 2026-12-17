#!/bin/sh
# Checks the artwork, and that install and uninstall place and remove it, using a
# temporary home and stand-ins for the build tools. Touches nothing outside it.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
failed=0
check() {
	what=$1
	shift
	"$@" >/dev/null 2>&1 || { echo "FAIL: $what"; failed=1; }
}
sizes="16 24 32 48 64 128 256 512"
icons="$here/packaging/icons"
shape() { grep -o ' d="[^"]*"' "$1"; }
check "the app icon and the header mark have a shape" [ -n "$(shape "$icons/skysworthlabs.svg")" ]
check "the app icon and the header mark are the same shape" \
	[ "$(shape "$icons/skysworthlabs.svg")" = "$(shape "$here/app/src/lib/mark.svg" 2>/dev/null)" ]
for s in $sizes; do
	check "$s px icon has that size" [ "$(identify -format '%wx%h' "$icons/$s.png" 2>/dev/null)" = "${s}x$s" ]
done
check "the window icon is the 256 px icon" cmp "$icons/256.png" "$here/app/src-tauri/icons/icon.png"

# A copy of the project holding only what install reads, with empty binaries.
copy="$root/project"
mkdir -p "$copy/app/src-tauri/icons" "$copy/app/src-tauri/target/release" "$copy/target/release" "$root/stub"
cp -r "$here/packaging" "$here/install" "$here/uninstall" "$copy/"
cp "$here/app/src-tauri/icons/icon.png" "$copy/app/src-tauri/icons/"
: >"$copy/target/release/skysworthlabsd"
: >"$copy/target/release/skysworthlabs"
: >"$copy/app/src-tauri/target/release/skysworthlabs-app"
: >"$copy/app/src-tauri/target/release/skysworthlabs-tray"
for tool in cargo pnpm pkg-config systemctl gtk-update-icon-cache; do
	printf '#!/bin/sh\n' >"$root/stub/$tool"
	chmod +x "$root/stub/$tool"
done
home="$root/home" data="$root/home/data"
mkdir -p "$home"
run() { env HOME="$home" XDG_DATA_HOME="$data" XDG_CONFIG_HOME="$home/config" PATH="$root/stub:$PATH" sh "$copy/$1"; }

check "install succeeds" run install
check "vector icon installed" cmp "$data/icons/hicolor/scalable/apps/skysworthlabs.svg" "$icons/skysworthlabs.svg"
for s in $sizes; do
	check "$s px icon installed" cmp "$data/icons/hicolor/${s}x$s/apps/skysworthlabs.png" "$icons/$s.png"
done
# Named after the window's app id, which is how Plasma finds the window's icon.
desktop="$data/applications/skysworthlabs-app.desktop"
check "menu entry names the app" grep -qx 'Name=Skysworth Labs' "$desktop"
check "menu entry uses the icon" grep -qx 'Icon=skysworthlabs' "$desktop"
check "menu entry claims the window" grep -qx 'StartupWMClass=skysworthlabs-app' "$desktop"
check "uninstall succeeds" run uninstall
check "no file of the app is left" [ -z "$(find "$home" -type f -name 'skysworthlabs*')" ]

[ "$failed" = 0 ] && echo "icon tests passed"
exit "$failed"
