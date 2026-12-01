#!/bin/sh
# Tests the tool checks in ./install with stub tools and a temporary home.
# Every case stops before anything would be built or installed.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
failed=0
check() {
	what=$1
	shift
	"$@" >/dev/null 2>&1 || { echo "FAIL: $what"; failed=1; }
}

stub() {
	printf '#!/bin/sh\n%s\n' "$2" >"$1"
	chmod +x "$1"
}
# A PATH holding only what is listed here, so the real toolchain stays hidden.
setup() {
	rm -rf "$root/home" "$root/bin" "$root/built"
	mkdir -p "$root/home" "$root/bin"
	ln -s "$(command -v dirname)" "$root/bin/dirname"
	for tool in "$@"; do stub "$root/bin/$tool" 'exit 0'; done
}
# Runs ./install and keeps its output and exit status.
run() {
	status=0
	env -i HOME="$root/home" PATH="$root/bin" /bin/sh "$here/../install" >"$root/out" 2>&1 || status=$?
}
says() { grep -qF -- "$1" "$root/out"; }

setup node pnpm cc pkg-config
run
check "a missing cargo fails the install" [ "$status" = 1 ]
check "cargo is named" says "missing: cargo"
check "the guide is pointed to" says "docs/installation.md"

setup
run
check "all missing tools are reported together" says "missing: cargo node pnpm cc pkg-config"

# rustup installs here, and an open terminal may not have it on PATH yet.
setup node pnpm cc pkg-config
mkdir -p "$root/home/.cargo/bin"
stub "$root/home/.cargo/bin/cargo" ": >'$root/built'; exit 7"
run
check "cargo from rustup is found outside PATH" [ -e "$root/built" ]
check "a failed build stops the install" [ "$status" = 7 ]

[ "$failed" = 0 ] && echo "install tests passed"
exit "$failed"
