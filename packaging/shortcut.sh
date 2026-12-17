#!/bin/sh
# Gives the Omen key to the hub in Plasma, unless something else already uses it.
# shortcut.sh install <app-binary> | shortcut.sh remove
set -eu
# SHORTCUT_ID names another entry, to remove one from an earlier project name.
id=${SHORTCUT_ID:-skysworthlabs-toggle.desktop}
key='Launch (2)'
data=${XDG_DATA_HOME:-$HOME/.local/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}
desktop=$data/applications/$id

usage() {
	echo "usage: shortcut.sh install <app-binary> | shortcut.sh remove" >&2
	exit 2
}

# Detect Plasma 6 or Plasma 5 configuration tools.
if command -v kwriteconfig6 >/dev/null; then
	kwrite=kwriteconfig6
	kread=$(command -v kreadconfig6 || true)
	ksycoca=kbuildsycoca6
elif command -v kwriteconfig5 >/dev/null; then
	kwrite=kwriteconfig5
	kread=$(command -v kreadconfig5 || true)
	ksycoca=kbuildsycoca5
else
	kwrite=
	kread=
	ksycoca=
fi

# Our entry in Plasma's shortcut settings.
setting() {
	tool=$1
	shift
	"$tool" --file kglobalshortcutsrc --group services --group "$id" --key _launch "$@"
}

rebuild() {
	[ -n "$ksycoca" ] && command -v "$ksycoca" >/dev/null || return 0
	"$ksycoca" >/dev/null 2>&1 || echo "Plasma was not told about the shortcut; log out and in to apply it."
}

# Another program's current key in the settings file.
bound() {
	[ -f "$config/kglobalshortcutsrc" ] || return 1
	awk -v key="$key" -v mine="[services][$id]" '
		/^\[/ { group = $0; next }
		group == mine || !index($0, "=") { next }
		{
			value = substr($0, index($0, "=") + 1)
			# Outside [services] the line is "current,default,description".
			if (group !~ /^\[services\]/) {
				gsub(/\\,/, " ", value)
				sub(/,.*/, "", value)
			}
			count = split(value, keys, /\\t/)
			for (i = 1; i <= count; i++) if (keys[i] == key) found = 1
		}
		END { exit !found }
	' "$config/kglobalshortcutsrc"
}

# Another program that asks for the key by default; Plasma does not write those down.
declared() {
	set --
	saved=$IFS
	IFS=:
	for dir in $data ${XDG_DATA_DIRS:-/usr/local/share:/usr/share}; do
		for file in "$dir"/applications/*.desktop "$dir"/kglobalaccel/*.desktop; do
			if [ -f "$file" ] && [ "${file##*/}" != "$id" ]; then set -- "$@" "$file"; fi
		done
	done
	IFS=$saved
	[ $# -gt 0 ] || return 1
	awk -v key="$key" '
		sub(/^X-KDE-Shortcuts=/, "") {
			count = split($0, keys, ",")
			for (i = 1; i <= count; i++) if (keys[i] == key) found = 1
		}
		END { exit !found }
	' "$@"
}

install_shortcut() {
	if [ -z "$kread" ] || [ -z "$kwrite" ]; then
		return 0
	fi
	current=$(setting "$kread" --default unset)
	free=yes
	if [ "$current" != "$key" ] && { bound || declared; }; then free=no; fi
	mkdir -p "$data/applications"
	{
		cat <<EOF
[Desktop Entry]
Type=Application
Name=Skysworth Labs: open or close
Exec=$1 --toggle
Icon=skysworthlabs
NoDisplay=true
X-KDE-GlobalAccel-CommandShortcut=true
EOF
		if [ "$free" = yes ]; then echo "X-KDE-Shortcuts=$key"; fi
	} >"$desktop"
	# A key chosen or switched off by the user stays as it is.
	if [ "$current" = unset ]; then
		if [ "$free" = yes ]; then
			setting "$kwrite" "$key"
		else
			echo "The Omen key is already used by another shortcut, so it was left alone."
			echo "To use it here, free it in System Settings > Keyboard > Shortcuts and run ./install again."
		fi
	fi
	rebuild
}

remove_shortcut() {
	rm -f "$desktop"
	if [ -n "$kwrite" ]; then setting "$kwrite" --delete; fi
	rebuild
}

case "${1:-}" in
install)
	[ $# = 2 ] || usage
	install_shortcut "$2"
	;;
remove)
	[ $# = 1 ] || usage
	remove_shortcut
	;;
*) usage ;;
esac
