#!/bin/sh
# Tests migrate.sh against a temporary home. Touches nothing outside it.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
failed=0
check() { # check <description> <command...>
	what=$1
	shift
	"$@" >/dev/null 2>&1 || { echo "FAIL: $what"; failed=1; }
}
absent() { [ ! -e "$1" ]; }

old_install() { # old_install <name>: what ./install under that name left
	n=$1
	mkdir -p "$data/$n/backups/original-AAAA" "$data/$n/backups/only-$n" "$config/$n"
	for f in "$bin/${n}d" "$bin/$n" "$bin/$n-app" "$data/applications/$n.desktop" \
		"$data/icons/hicolor/256x256/apps/$n.png" "$config/systemd/user/${n}d.service"; do
		echo old >"$f"
	done
	echo "original $n" >"$data/$n/backups/original-AAAA/manifest.json"
	echo "manual $n" >"$data/$n/backups/only-$n/manifest.json"
	echo "lights $n" >"$config/$n/keyboard.json"
}
setup() { # setup <old name>...: a fresh home with those installed
	rm -rf "$root/home" "$root/stub"
	export HOME="$root/home" XDG_DATA_HOME="$root/home/data" XDG_CONFIG_HOME="$root/home/config"
	bin="$HOME/.local/bin" data="$XDG_DATA_HOME" config="$XDG_CONFIG_HOME"
	mkdir -p "$bin" "$data/applications" "$data/icons/hicolor/256x256/apps" "$config/systemd/user" "$root/stub"
	for name; do old_install "$name"; done
	cat >"$root/stub/systemctl" <<STUB
#!/bin/sh
unit=
for a; do case \$a in *.service) unit=\${a%.service} ;; esac; done
if [ -e "$bin/\$unit" ]; then state=files-present; else state=files-gone; fi
echo "\$* \$state" >>"$root/systemctl.log"
STUB
	chmod +x "$root/stub/systemctl"
	# No test may reach the real Plasma settings.
	printf '#!/bin/sh\necho "$*" >>"%s"\n' "$root/kwrite.log" >"$root/stub/kwriteconfig6"
	printf '#!/bin/sh\n' >"$root/stub/kbuildsycoca6"
	chmod +x "$root/stub/kwriteconfig6" "$root/stub/kbuildsycoca6"
	: >"$root/kwrite.log"
	: >"$root/systemctl.log"
}
migrate() { PATH="$root/stub:$PATH" sh "$here/migrate.sh"; }

for name in strikelabs victuslabs localhub; do
	setup "$name"
	check "$name: migration succeeds" migrate
	check "$name: old service is disabled before its files go" grep -qx -- "--user disable --now ${name}d.service files-present" "$root/systemctl.log"
	check "$name: original mouse backup copied" cmp "$data/skysworthlabs/backups/original-AAAA/manifest.json" "$data/$name/backups/original-AAAA/manifest.json"
	check "$name: manual backup copied" cmp "$data/skysworthlabs/backups/only-$name/manifest.json" "$data/$name/backups/only-$name/manifest.json"
	check "$name: keyboard lighting copied" cmp "$config/skysworthlabs/keyboard.json" "$config/$name/keyboard.json"
	check "$name: original backup still at the old place" grep -qx "original $name" "$data/$name/backups/original-AAAA/manifest.json"
	check "$name: old keyboard file still there" grep -qx "lights $name" "$config/$name/keyboard.json"
	for f in "$bin/${name}d" "$bin/$name" "$bin/$name-app" "$data/applications/$name.desktop" \
		"$data/icons/hicolor/256x256/apps/$name.png" "$config/systemd/user/${name}d.service"; do
		check "removed $f" absent "$f"
	done
	before=$(find "$root/home" -type f -exec cksum {} + | sort)
	: >"$root/systemctl.log"
	check "$name: second run succeeds" migrate
	check "$name: second run changes no file" [ "$before" = "$(find "$root/home" -type f -exec cksum {} + | sort)" ]
	check "$name: second run leaves systemd alone" [ ! -s "$root/systemctl.log" ]
done

setup strikelabs
for f in storage.json network.json performance.json settings.json; do echo "$f" >"$config/strikelabs/$f"; done
for f in "$data/applications/strikelabs-app.desktop" "$data/applications/strikelabs-toggle.desktop" \
	"$data/icons/hicolor/scalable/apps/strikelabs.svg" "$data/icons/hicolor/48x48/apps/strikelabs.png"; do
	mkdir -p "$(dirname "$f")"
	echo old >"$f"
done
check "migration from Strike Labs succeeds" migrate
for f in storage.json network.json performance.json settings.json; do
	check "Strike Labs $f copied" cmp "$config/skysworthlabs/$f" "$config/strikelabs/$f"
done
for f in "$data/applications/strikelabs-app.desktop" "$data/applications/strikelabs-toggle.desktop" \
	"$data/icons/hicolor/scalable/apps/strikelabs.svg" "$data/icons/hicolor/48x48/apps/strikelabs.png"; do
	check "removed $f" absent "$f"
done
check "the old shortcut gives up its key" grep -q -- '--group strikelabs-toggle.desktop .*--delete' "$root/kwrite.log"

setup strikelabs victuslabs
check "migration with two earlier names succeeds" migrate
check "Strike Labs backup is newest and wins" grep -qx 'original strikelabs' "$data/skysworthlabs/backups/original-AAAA/manifest.json"

setup victuslabs localhub
check "migration from both succeeds" migrate
check "VictusLabs backup wins" grep -qx 'original victuslabs' "$data/skysworthlabs/backups/original-AAAA/manifest.json"
check "VictusLabs lighting wins" grep -qx 'lights victuslabs' "$config/skysworthlabs/keyboard.json"
check "VictusLabs-only backup copied" grep -qx 'manual victuslabs' "$data/skysworthlabs/backups/only-victuslabs/manifest.json"
check "LocalHub fills the gaps" grep -qx 'manual localhub' "$data/skysworthlabs/backups/only-localhub/manifest.json"
check "both old services disabled" [ "$(grep -c 'disable --now' "$root/systemctl.log")" = 2 ]
check "no old program is left" [ -z "$(ls "$bin")" ]

setup victuslabs
mkdir -p "$data/skysworthlabs/backups/original-AAAA" "$config/skysworthlabs"
echo newer >"$data/skysworthlabs/backups/original-AAAA/manifest.json"
echo newer >"$config/skysworthlabs/keyboard.json"
check "migration with newer data succeeds" migrate
check "existing backup is not overwritten" grep -qx newer "$data/skysworthlabs/backups/original-AAAA/manifest.json"
check "existing lighting is not overwritten" grep -qx newer "$config/skysworthlabs/keyboard.json"
check "missing backups are still added" grep -qx 'manual victuslabs' "$data/skysworthlabs/backups/only-victuslabs/manifest.json"

setup victuslabs # a copy that dies half way, as with a full disk
cat >"$root/stub/cp" <<'STUB'
#!/bin/sh
for last; do :; done
mkdir -p "$last"
exit 1
STUB
chmod +x "$root/stub/cp"
if migrate >/dev/null 2>&1; then echo "FAIL: a failed copy must stop the migration"; failed=1; fi
check "no half-copied backups appear" absent "$data/skysworthlabs/backups"
check "old program survives a failed copy" [ -e "$bin/victuslabsd" ]
rm "$root/stub/cp"
check "a rerun completes the copy" migrate
check "backup present after rerun" grep -qx 'original victuslabs' "$data/skysworthlabs/backups/original-AAAA/manifest.json"

setup
check "a machine that never had an earlier name is fine" migrate

[ "$failed" = 0 ] && echo "migration tests passed"
exit "$failed"
