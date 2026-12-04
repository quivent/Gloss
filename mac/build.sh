#!/bin/zsh
# Builds Lectern.app: core static library (release), the Swift app (release),
# then assembles and ad-hoc signs mac/Lectern.app. Output stays in mac/.build.
set -euo pipefail
here=${0:A:h}
root=${here:h}

free_kb=$(df -k "$HOME" | awk 'NR==2 {print $4}')
# Floor: 9 GiB by default. Jay may lower it for a build with
# LECTERN_DISK_FLOOR_GIB (granted 2026-12-04); never below 4 GiB.
floor_gib=${LECTERN_DISK_FLOOR_GIB:-9}
(( floor_gib < 4 )) && floor_gib=4
floor_kb=$(( floor_gib * 1048576 ))
if (( free_kb < floor_kb )); then
  echo "mac/build.sh: only $((free_kb/1048576)) GiB free (floor $floor_gib GiB); not building" >&2
  exit 75
fi

echo "==> lectern-core (release static library)"
"$root/tools/cargo" build --release -p lectern-core

echo "==> Lectern (swift build -c release)"
cd "$here"
# The Rust std objects carry a macOS 15 build version; the app targets 14. The linker
# notes that per object; it is harmless, so those lines are filtered.
# SwiftPM does not track the Rust static library as an input: when the core
# changed and the Swift sources did not, it would keep the old core linked.
lib="$here/../target/release/liblectern_core.a"
prev="$here/.build/release/Lectern"
if [[ -f "$prev" && "$lib" -nt "$prev" ]]; then rm -f "$prev"; fi
swift build -c release --scratch-path "$here/.build" 2>&1 | grep -v "was built for newer 'macOS' version" || true
bin="$(swift build -c release --scratch-path "$here/.build" --show-bin-path)/Lectern"
[[ -x "$bin" ]] || { echo "mac/build.sh: build failed" >&2; exit 1; }

echo "==> Lectern.app"
app="$here/Lectern.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/Lectern"
strip -x "$app/Contents/MacOS/Lectern"
cp "$here/Resources/Info.plist" "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"
codesign --force --sign - "$app"
echo "built $app ($(du -sh "$app" | cut -f1))"
