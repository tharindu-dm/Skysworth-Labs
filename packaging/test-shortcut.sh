#!/bin/sh
# Tests shortcut.sh in a temporary home, with KDE's real configuration tools.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
if ! command -v kwriteconfig6 >/dev/null; then
	echo "shortcut tests skipped: KDE tools are not installed"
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

setup() {
	rm -rf "$root/home" "$root/stub"
	export HOME="$root/home" XDG_DATA_HOME="$root/home/data" XDG_CONFIG_HOME="$root/home/config" XDG_CACHE_HOME="$root/home/cache"
	export XDG_DATA_DIRS="$root/home/system"
	mkdir -p "$XDG_CONFIG_HOME" "$root/stub"
	printf '#!/bin/sh\necho x >>"%s/rebuilt"\n' "$root" >"$root/stub/kbuildsycoca6"
	chmod +x "$root/stub/kbuildsycoca6"
	rm -f "$root/rebuilt"
	rc="$XDG_CONFIG_HOME/kglobalshortcutsrc"
	desktop="$XDG_DATA_HOME/applications/skysworthlabs-toggle.desktop"
}
shortcut() { PATH="$root/stub:$PATH" sh "$here/shortcut.sh" "$@"; }
ours() { kreadconfig6 --file kglobalshortcutsrc --group services --group skysworthlabs-toggle.desktop --key _launch; }

setup
check "install succeeds" shortcut install /opt/bin/skysworthlabs-app
check "the command toggles the window" grep -qx 'Exec=/opt/bin/skysworthlabs-app --toggle' "$desktop"
check "it stays out of the menus" grep -qx 'NoDisplay=true' "$desktop"
check "KDE treats it as a command shortcut" grep -qx 'X-KDE-GlobalAccel-CommandShortcut=true' "$desktop"
check "the default key is declared" grep -qxF 'X-KDE-Shortcuts=Launch (2)' "$desktop"
check "the Omen key is registered" [ "$(ours)" = "Launch (2)" ]
check "the desktop is told" [ -s "$root/rebuilt" ]
before=$(cat "$rc" "$desktop")
check "installing again succeeds" shortcut install /opt/bin/skysworthlabs-app
check "and changes nothing" [ "$before" = "$(cat "$rc" "$desktop")" ]

setup
kwriteconfig6 --file kglobalshortcutsrc --group services --group skysworthlabs-toggle.desktop --key _launch "Meta+O"
check "install with a chosen key succeeds" shortcut install /opt/bin/skysworthlabs-app
check "the chosen key is kept" [ "$(ours)" = "Meta+O" ]

setup
kwriteconfig6 --file kglobalshortcutsrc --group services --group other.desktop --key _launch "Launch (2)"
shortcut install /opt/bin/skysworthlabs-app >"$root/said" 2>&1 || { echo "FAIL: install with a taken key"; failed=1; }
check "says the key is taken" grep -q 'already used' "$root/said"
check "registers nothing" [ -z "$(ours)" ]
check "declares no default that could take it" refused grep -q 'X-KDE-Shortcuts' "$desktop"
check "the other program keeps its key" [ "$(kreadconfig6 --file kglobalshortcutsrc --group services --group other.desktop --key _launch)" = "Launch (2)" ]

setup
printf '[kwin]\nSomething=Meta+X\\tLaunch (2),none,Something\n' >"$rc"
check "a second key in a list counts as taken" shortcut install /opt/bin/skysworthlabs-app
check "so nothing is registered" [ -z "$(ours)" ]

setup
printf '[kwin]\nSomething=none,Launch (2),Something\n' >"$rc"
check "a default that was switched off does not count" shortcut install /opt/bin/skysworthlabs-app
check "so the key is registered" [ "$(ours)" = "Launch (2)" ]

check "remove succeeds" shortcut remove
check "the command is gone" [ ! -e "$desktop" ]
check "the registration is gone" [ -z "$(ours)" ]
check "removing twice is fine" shortcut remove

# A program that only declares the key as its default is not in the settings file.
for dir in system/applications system/kglobalaccel data/applications; do
	setup
	mkdir -p "$root/home/$dir"
	printf '[Desktop Entry]\nExec=other\nX-KDE-Shortcuts=Meta+Y,Launch (2)\n' >"$root/home/$dir/other.desktop"
	check "install beside a default in $dir succeeds" shortcut install /opt/bin/skysworthlabs-app
	check "a default declared in $dir counts as taken" [ -z "$(ours)" ]
done

setup
mkdir -p "$root/bare"
for tool in sh mkdir cat rm awk dirname; do ln -sf "$(command -v $tool)" "$root/bare/$tool"; done
check "works without KDE tools" env PATH="$root/bare" sh "$here/shortcut.sh" install /opt/bin/skysworthlabs-app
check "an unknown action is refused" refused shortcut frobnicate

[ "$failed" = 0 ] && echo "shortcut tests passed"
exit "$failed"
