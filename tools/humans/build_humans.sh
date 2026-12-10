#!/usr/bin/env bash
# Build the Vigil human assets (assets/humans/) from official CC0 sources.
#
#   tools/humans/build_humans.sh                 fetch (if needed), install, build, previews
#   tools/humans/build_humans.sh --check         validate assets/humans/ only (no Blender)
#   tools/humans/build_humans.sh --no-previews   build without the Cycles preview renders
#   tools/humans/build_humans.sh --only resident_female
#
# Sources (official MakeHuman community servers, CC0 assets; MPFB2 is GPLv3
# tooling only, its outputs are not covered by the GPL):
#   https://extensions.blender.org (MPFB 2.0.18 extension, maintainer Joel Palmius;
#     project page http://static.makehumancommunity.org/mpfb.html)
#   https://files.makehumancommunity.org/asset_packs/<pack>/<pack>_cc0.zip
# Downloads live in $HUMANS_CACHE (default ~/.cache/vigil-humans) and are
# verified against tools/humans/SHA256SUMS before use. Blender runs with an
# isolated user directory inside the cache, so the user's own Blender setup
# is never touched.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CACHE="${HUMANS_CACHE:-$HOME/.cache/vigil-humans}"
BLENDER="${BLENDER:-$HOME/tools/blender-5.2.3-linux-x64/blender}"
OUT="${HUMANS_OUT:-$ROOT/assets/humans}"
export BLENDER_USER_RESOURCES="$CACHE/blender-user"

MPFB_ZIP="mpfb-2.0.18.zip"
# Content-addressed download from the official Blender Extensions platform (the URL carries the SHA-256).
MPFB_URL="https://extensions.blender.org/download/sha256:c075b3e9b94b8e5556a5f03f4653602d02ea306de08126e8f55ed6dee28a2dad/add-on-mpfb-v2.0.18.zip"
PACKS=(makehuman_system_assets hair01 dress01 pants01 shirts01)

for a in "$@"; do
  if [ "$a" = "--check" ]; then
    exec python3 "$HERE/check_assets.py" "$OUT"
  fi
done

fail() { echo "ERROR: $*" >&2; exit 1; }
[ -x "$BLENDER" ] || fail "Blender not found at $BLENDER (set BLENDER=...)"
mkdir -p "$CACHE"

fetch() {
  local name="$1" url="$2"
  if [ ! -f "$CACHE/$name" ]; then
    echo "fetch: $url"
    curl -fL --retry 3 -o "$CACHE/$name.part" "$url"
    mv "$CACHE/$name.part" "$CACHE/$name"
  fi
}

fetch "$MPFB_ZIP" "$MPFB_URL"
for p in "${PACKS[@]}"; do
  fetch "${p}_cc0.zip" "https://files.makehumancommunity.org/asset_packs/$p/${p}_cc0.zip"
done
(cd "$CACHE" && sha256sum -c "$HERE/SHA256SUMS") || fail "checksum mismatch in $CACHE (delete the bad file to refetch)"

# MPFB extension into the isolated user dir (idempotent).
if [ ! -f "$BLENDER_USER_RESOURCES/extensions/user_default/mpfb/__init__.py" ]; then
  "$BLENDER" --background --factory-startup --command extension install-file -r user_default -e "$CACHE/$MPFB_ZIP"
fi

# Asset packs into MPFB's user data dir (idempotent: one marker per pack).
DATA="$BLENDER_USER_RESOURCES/extensions/.user/user_default/mpfb/data"
mkdir -p "$DATA"
for p in "${PACKS[@]}"; do
  if [ ! -f "$DATA/packs/$p.json" ]; then
    echo "install pack: $p"
    unzip -qo "$CACHE/${p}_cc0.zip" -d "$DATA"
  fi
done

mkdir -p "$OUT"
"$BLENDER" --background --python "$HERE/build_humans.py" -- --out "$OUT" --data "$DATA" "$@"
# Pack every GLB in place (gltfpack via tools/assets/pack_glb.py): the packed file is
# the only copy, read by three.js and by vigil-body (vigil-glb); checked against the
# build output with `vigil_body compare`.
python3 "$HERE/pack_outputs.py" --dir "$OUT"
# Each mesh part's NIR surface and each character's sex into manifest.json (vigil-body reads them).
python3 "$HERE/surfaces.py" --dir "$OUT"
# The breathing morph targets (rib cage, abdomen) into every packed file (vigil-body
# `breath`: sparse float accessors, only the moving vertices, in each mesh's quantized units;
# a file with matching targets is kept, older breathing targets replaced; `--check` verifies them).
(cd "$ROOT/code" && "$HOME/.cargo/bin/cargo" run --release -q -p vigil-body --bin vigil_body -- breath --dir "$(cd "$OUT" && pwd)")
python3 "$HERE/check_assets.py" "$OUT"
