#!/usr/bin/env bash
# Build the scene assets (assets/scene) from their pinned sources.
#
#   tools/scene/build_scene.sh            fetch (or verify) the inputs, build every
#                                         asset in Blender, pack, write the manifest,
#                                         check it and every published layout
#   tools/scene/build_scene.sh --check    the checks only: inputs pinned, tools'
#                                         self-tests, manifest vs files, layouts fit
#
# Inputs: tools/scene/sources.json and materials.json (hand-written), the files
# tools/scene/fetch.py downloads from their official sources into $SCENE_CACHE
# (default ~/.cache/vigil-scene) and pins in tools/scene/SHA256SUMS.
# Tools: Blender 5.2 ($BLENDER), gltfpack 1.3 (tools/assets/pack_glb.py --fetch),
# pdftotext (poppler), cargo.
# The Blender output (plain GLBs and build records) goes to $SCENE_CACHE/build,
# rewritten on every run; assets/scene/ holds the packed files and the manifest.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
CACHE="${SCENE_CACHE:-$HOME/.cache/vigil-scene}"
BLENDER="${BLENDER:-$HOME/tools/blender-5.2.3-linux-x64/blender}"
PY="${PYTHON:-python3}"
CARGO="${CARGO:-cargo}"
export SCENE_CACHE="$CACHE"

checks() {
  "$PY" -I "$ROOT/tools/scene/spectra.py" --check
  "$PY" -I "$ROOT/tools/scene/p2040.py" --check
  "$PY" -I "$ROOT/tools/scene/fetch.py" --check
  "$PY" -I "$ROOT/tools/assets/pack_glb.py" --check "$ROOT"/assets/scene/*.glb
  "$PY" -I "$ROOT/tools/scene/publish.py" --check
  (cd "$ROOT/code" && "$CARGO" run --release -q -p vigil-scene --bin vigil_scene -- check | tail -1)
}

if [ "${1:-}" = "--check" ]; then
  checks
  exit 0
fi

"$PY" -I "$ROOT/tools/scene/fetch.py"
[ -x "$BLENDER" ] || { echo "build_scene: no Blender at $BLENDER (set BLENDER)" >&2; exit 1; }
mkdir -p "$CACHE/build"
if ! "$BLENDER" -b --factory-startup --python-exit-code 1 -P "$ROOT/tools/scene/build_assets.py" -- \
  --repo "$ROOT" --cache "$CACHE" --out "$CACHE/build" > "$CACHE/build/blender.log" 2>&1; then
  tail -30 "$CACHE/build/blender.log" >&2
  echo "build_scene: the Blender build failed (log: $CACHE/build/blender.log)" >&2
  exit 1
fi
grep "^build_assets:" "$CACHE/build/blender.log"
"$PY" -I "$ROOT/tools/scene/publish.py" --build "$CACHE/build"
checks
