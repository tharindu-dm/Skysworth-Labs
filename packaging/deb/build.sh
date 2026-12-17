#!/bin/sh
# Builds skysworthlabs_<version>_amd64.deb from the built tree (see packaging/arch/PKGBUILD for the build steps).
# Run: sh packaging/deb/build.sh [output-dir]   Needs dpkg-deb.
set -eu
umask 022
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$(dirname "$here")")
out=${1:-$root}
command -v dpkg-deb >/dev/null || { echo "build.sh: dpkg-deb is missing (install dpkg)" >&2; exit 1; }
version=$(sed -n 's/^Version: //p' "$here/control")
tree=$(mktemp -d)
trap 'rm -rf "$tree"' EXIT

sh "$root/packaging/stage.sh" "$tree"
install -d "$tree/DEBIAN"
cp "$here/control" "$tree/DEBIAN/control"
echo "Installed-Size: $(du -sk "$tree" | cut -f1)" >>"$tree/DEBIAN/control"
install -m755 "$here/prerm" "$tree/DEBIAN/prerm"
install -m755 "$here/postinst" "$tree/DEBIAN/postinst"
install -m755 "$here/postrm" "$tree/DEBIAN/postrm"
dpkg-deb --root-owner-group --build "$tree" "$out/skysworthlabs_${version}_amd64.deb"
