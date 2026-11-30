#!/bin/sh
# Redraw the PNG icons from packaging/icons/skysworthlabs.svg. Needs rsvg-convert.
set -eu
cd "$(dirname "$0")"
for s in 16 24 32 48 64 128 256 512; do
	rsvg-convert -w "$s" -h "$s" icons/skysworthlabs.svg -o "icons/$s.png"
done
cp icons/256.png ../app/src-tauri/icons/icon.png
