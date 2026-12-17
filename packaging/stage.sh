#!/bin/sh
# Lays out a system package under DESTDIR from the built binaries. Every package format calls this,
# so they all ship the same files. Build first (see packaging/arch/PKGBUILD).
# Run: sh packaging/stage.sh <destdir>
set -eu
umask 022
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
dest=${1:?usage: stage.sh <destdir>}
rel=${RELEASE_DIR:-$root/target/release}
app=${APP_RELEASE_DIR:-$root/app/src-tauri/target/release}

for f in "$rel/skysworthlabsd" "$rel/skysworthlabs" "$rel/skysworthlabs-rootd" "$app/skysworthlabs-app" "$app/skysworthlabs-tray"; do
	[ -f "$f" ] || { echo "stage: $f is not built" >&2; exit 1; }
done

install -Dm755 "$rel/skysworthlabsd" "$dest/usr/bin/skysworthlabsd"
install -Dm755 "$rel/skysworthlabs" "$dest/usr/bin/skysworthlabs"
install -Dm755 "$app/skysworthlabs-app" "$dest/usr/bin/skysworthlabs-app"
install -Dm755 "$app/skysworthlabs-tray" "$dest/usr/bin/skysworthlabs-tray"
install -Dm755 "$here/skysworthlabs-root-setup" "$dest/usr/bin/skysworthlabs-root-setup"
install -Dm755 "$rel/skysworthlabs-rootd" "$dest/usr/lib/skysworthlabs/skysworthlabs-rootd"

# The source units point at a per-user or /usr/local install; a package lives in /usr.
user_units="$dest/usr/lib/systemd/user"
system_units="$dest/usr/lib/systemd/system"
for unit in skysworthlabsd.service skysworthlabs-tray.service; do
	install -d "$user_units"
	sed 's|%h/.local/bin|/usr/bin|' "$here/$unit" >"$user_units/$unit"
	chmod 644 "$user_units/$unit"
done
install -d "$system_units"
sed 's|/usr/local/lib/skysworthlabs|/usr/lib/skysworthlabs|' "$here/skysworthlabs-rootd.service" \
	>"$system_units/skysworthlabs-rootd.service"
# No group yet: the socket stays root-only until skysworthlabs-root-setup names the user's.
sed '/^SocketGroup=@GROUP@$/d' "$here/skysworthlabs-rootd.socket" >"$system_units/skysworthlabs-rootd.socket"
chmod 644 "$system_units"/skysworthlabs-rootd.*

install -Dm644 "$here/70-skysworthlabs.rules" "$dest/usr/lib/udev/rules.d/70-skysworthlabs.rules"
install -Dm644 "$here/io.skysworthlabs.rootd.policy" "$dest/usr/share/polkit-1/actions/io.skysworthlabs.rootd.policy"
install -Dm644 "$here/skysworthlabs-app.desktop" "$dest/usr/share/applications/skysworthlabs-app.desktop"
install -Dm644 "$here/icons/skysworthlabs.svg" "$dest/usr/share/icons/hicolor/scalable/apps/skysworthlabs.svg"
for size in 16 24 32 48 64 128 256 512; do
	install -Dm644 "$here/icons/$size.png" "$dest/usr/share/icons/hicolor/${size}x$size/apps/skysworthlabs.png"
done
install -Dm644 "$root/LICENSE" "$dest/usr/share/licenses/skysworthlabs/LICENSE"
