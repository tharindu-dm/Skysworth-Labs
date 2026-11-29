#!/bin/sh
# Take over from an installed VictusLabs or LocalHub (the project's earlier
# names): stop their services, copy their data, remove their programs. Old data
# is never changed. The newer name goes first, so its data wins.
set -eu
bin="$HOME/.local/bin"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
config="${XDG_CONFIG_HOME:-$HOME/.config}"
units="$config/systemd/user"
earlier="victuslabs localhub"

# Copies what the destination lacks. Each item appears whole or not at all.
copy_whole() { # copy_whole <source> <destination>
	[ -e "$1" ] || return 0
	[ ! -e "$2" ] || return 0
	mkdir -p "$(dirname "$2")"
	rm -rf "$2.migrating"
	if ! cp -a "$1" "$2.migrating"; then
		rm -rf "$2.migrating"
		echo "Could not copy $1. Nothing was removed; free the space and run ./install again." >&2
		exit 1
	fi
	mv "$2.migrating" "$2"
}

for name in $earlier; do
	if [ -e "$units/${name}d.service" ]; then
		systemctl --user disable --now "${name}d.service"
	fi
done

new="$data/strikelabs/backups"
for name in $earlier; do
	old="$data/$name/backups"
	if [ -d "$new" ]; then
		for item in "$old"/*; do
			copy_whole "$item" "$new/${item##*/}"
		done
	else
		copy_whole "$old" "$new"
	fi
	copy_whole "$config/$name/keyboard.json" "$config/strikelabs/keyboard.json"
done

# Only now that every copy worked.
reload=
for name in $earlier; do
	rm -f "$bin/${name}d" "$bin/$name" "$bin/$name-app" \
		"$data/applications/$name.desktop" "$data/icons/hicolor/256x256/apps/$name.png"
	if [ -e "$units/${name}d.service" ]; then
		rm -f "$units/${name}d.service"
		reload=yes
	fi
done
if [ -n "$reload" ]; then
	systemctl --user daemon-reload
fi
