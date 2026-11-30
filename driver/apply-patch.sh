#!/bin/sh
# Turn a copy of driver 0.0.2 into Skysworth Labs 0.0.3. Usage: apply-patch.sh <copy>
set -eu
here=$(cd "$(dirname "$0")" && pwd)
patch -s -d "$1" -p1 --fuzz=0 <"$here/fan-release.patch"
sed -i 's/^PACKAGE_VERSION="0\.0\.2"$/PACKAGE_VERSION="0.0.3"/' "$1/dkms.conf"
grep -qx 'PACKAGE_VERSION="0.0.3"' "$1/dkms.conf" || {
	echo "apply-patch.sh: $1 is not a copy of driver 0.0.2" >&2
	exit 1
}
