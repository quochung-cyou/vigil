#!/usr/bin/env bash
# Build the hardware CAD (web/public/hardware/cad/) from the vigil-hw assembly export.
#
#   tools/cad/build_cad.sh                 set up (first run), build every device
#   tools/cad/build_cad.sh --only robot    one device
#   tools/cad/build_cad.sh --check         verify the committed CAD against the export (no build)
#   tools/cad/build_cad.sh --self-test     unit tests of the builders, mesher, GLB writer, print checks
#
# Run vigil_robot_files --web-out first: the CAD reads web/public/hardware/assembly.json
# and refuses an export whose sha256 is not the one its manifest records.
#
# Tools (official sources, pinned):
#   build123d 0.13.0 (Apache-2.0, PyPI; OpenCASCADE via cadquery-ocp-novtk), exact
#     versions in tools/cad/requirements.lock, in a private venv ($CAD_VENV)
#   gltfpack 1.3.0 (MIT, npm package by the meshoptimizer author), in $GLTFPACK_DIR
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CAD_VENV="${CAD_VENV:-$HOME/tools/venvs/vigil-cad}"
GLTFPACK_VERSION="1.3.0"
GLTFPACK_DIR="${GLTFPACK_DIR:-$HOME/tools/gltfpack-$GLTFPACK_VERSION}"
UV="${UV:-$(command -v uv || echo "$HOME/.local/bin/uv")}"
NODE_BIN="${NODE_BIN:-$HOME/tools/node-v24.22.2-linux-x64/bin}"
export PATH="$NODE_BIN:$PATH"  # gltfpack is a Node program
PYTHON_FOR_VENV="${PYTHON_FOR_VENV:-python3.13}"

fail() { echo "ERROR: $*" >&2; exit 1; }

if [ ! -x "$CAD_VENV/bin/python" ]; then
  [ -x "$UV" ] || fail "uv not found (set UV=...)"
  "$UV" venv -q --python "$PYTHON_FOR_VENV" "$CAD_VENV"
fi
if ! cmp -s <("$UV" pip freeze -q --python "$CAD_VENV/bin/python" 2>/dev/null) "$HERE/requirements.lock"; then
  "$UV" pip install -q --python "$CAD_VENV/bin/python" -r "$HERE/requirements.lock"
fi

GLTFPACK="$GLTFPACK_DIR/node_modules/.bin/gltfpack"
if [ ! -x "$GLTFPACK" ]; then
  command -v npm >/dev/null || fail "npm not found (needed once to install gltfpack $GLTFPACK_VERSION)"
  npm install -s --no-audit --no-fund --prefix "$GLTFPACK_DIR" "gltfpack@$GLTFPACK_VERSION"
fi

exec env GLTFPACK="$GLTFPACK" "$CAD_VENV/bin/python" -I "$HERE/build_cad.py" "$@"
