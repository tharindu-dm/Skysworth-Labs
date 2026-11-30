#!/bin/sh
# Loads a rendered ruleset into the real kernel, inside a throwaway network namespace.
# No root needed; skipped where user namespaces or nftables are unavailable.
set -eu
cd "$(dirname "$0")/../../.."
if ! command -v nft >/dev/null || ! unshare -rn true 2>/dev/null; then
	echo "ruleset load test skipped: no nft or user namespaces"
	exit 0
fi
file=$(mktemp)
trap 'rm -f "$file"' EXIT
uid=$(id -u)
cargo run -q -p skysworthlabs-rootd --example ruleset -- /sys/fs/cgroup "$uid" >"$file"
if grep -q 'socket cgroupv2' "$file"; then
	unshare -rn sh -c 'nft -f "$1" && nft -f "$1" && nft -j list counters table inet skysworthlabs >/dev/null' sh "$file"
	echo "ruleset load test passed ($(grep -c 'counter up_' "$file") apps)"
else
	echo "ruleset load test skipped: no app groups are running"
fi
