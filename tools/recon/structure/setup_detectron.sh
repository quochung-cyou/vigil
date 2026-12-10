#!/usr/bin/env bash
# The Detectron2 baseline's Python environment (O1): CPU-only PyTorch and
# Detectron2 built from the pinned clone, in $RECON_DIR/venv-detectron.
#
#   RECON_DIR=<code/target-recon> setup_detectron.sh resolve   a new venv from requirements-detectron.in;
#                                                              writes requirements-detectron.lock (hashes)
#   RECON_DIR=... setup_detectron.sh install                   a new venv from the lock (--require-hashes)
#   setup_detectron.sh --check                                 self-test (no installs)
#
# Both then build Detectron2 from $RECON_DIR/src/detectron2 (FORCE_CUDA=0, 2 jobs, nice 19)
# and record its commit and the model-zoo weights' sha256 in venv-detectron/PROVENANCE.txt.
# An existing venv is never replaced: move it aside first.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
# The interpreter: uv's managed CPython 3.12 (the main recon venv's; the system 3.12 has no ensurepip).
UV="${UV:-$HOME/.local/bin/uv}"
PY=/usr/bin/python3.12   # only for pylock.py (standard library)
TORCH_INDEX=https://download.pytorch.org/whl/cpu
# The model zoo's Mask R-CNN R50-FPN 3x (COCO-InstanceSegmentation/mask_rcnn_R_50_FPN_3x.yaml),
# as detectron2/model_zoo/model_zoo.py names it: "COCO-InstanceSegmentation/mask_rcnn_R_50_FPN_3x.yaml": "137849600/model_final_f10217.pkl".
WEIGHTS_URL=https://dl.fbaipublicfiles.com/detectron2/COCO-InstanceSegmentation/mask_rcnn_R_50_FPN_3x/137849600/model_final_f10217.pkl

fail() { echo "setup_detectron.sh: $*" >&2; exit 1; }

new_venv() {
  [ ! -e "$VENV" ] || fail "$VENV exists: move it aside first"
  "$UV" venv -q --seed --python 3.12 "$VENV"
  nice -n 19 "$VENV/bin/pip" install -q --upgrade pip
}

build_detectron() {
  local src="$RECON_DIR/src/detectron2"
  [ -d "$src/.git" ] || fail "no detectron2 clone at $src"
  CUDA_VISIBLE_DEVICES= FORCE_CUDA=0 MAX_JOBS=2 nice -n 19 "$VENV/bin/pip" install -q --no-build-isolation --no-deps "$src"
  mkdir -p "$RECON_DIR/runs/objects/weights"
  local w="$RECON_DIR/runs/objects/weights/model_final_f10217.pkl"
  [ -f "$w" ] || curl -sSfL -o "$w" "$WEIGHTS_URL"
  {
    echo "python: $("$VENV/bin/python" -V)"
    echo "detectron2 commit: $(git -C "$src" rev-parse HEAD)"
    echo "weights: $WEIGHTS_URL"
    echo "weights sha256: $(sha256sum "$w" | cut -d' ' -f1)"
    "$VENV/bin/pip" freeze
  } > "$VENV/PROVENANCE.txt"
  CUDA_VISIBLE_DEVICES= "$VENV/bin/python" -I "$HERE/maskrcnn_detect.py" --versions >> "$VENV/PROVENANCE.txt"
  tail -1 "$VENV/PROVENANCE.txt"
}

self_check() {
  bash -n "$0" || fail "syntax"
  [ -f "$HERE/requirements-detectron.in" ] || fail "no requirements-detectron.in"
  grep -q '^torch==[0-9.]*+cpu$' "$HERE/requirements-detectron.in" || fail "torch not pinned to a CPU build"
  grep -q '^torchvision==[0-9.]*+cpu$' "$HERE/requirements-detectron.in" || fail "torchvision not pinned to a CPU build"
  if [ -f "$HERE/requirements-detectron.lock" ]; then
    ! grep -vE '^(#|$)' "$HERE/requirements-detectron.lock" | grep -vq -- '--hash=sha256:[0-9a-f]\{64\}$' || fail "a lock line has no sha256"
  fi
  "$PY" -I "$HERE/pylock.py" > /dev/null 2>&1 && fail "pylock.py accepted no report"
  echo "check: OK"
}

case "${1:-}" in
  --check) self_check; exit 0 ;;
  resolve|install) ;;
  *) sed -n '2,13p' "$0"; exit 2 ;;
esac
: "${RECON_DIR:?set RECON_DIR to code/target-recon}"
VENV="$RECON_DIR/venv-detectron"
new_venv
if [ "$1" = resolve ]; then
  nice -n 19 "$VENV/bin/pip" install -q --extra-index-url "$TORCH_INDEX" --report "$VENV/pip-report.json" -r "$HERE/requirements-detectron.in"
  "$PY" -I "$HERE/pylock.py" "$VENV/pip-report.json" > "$HERE/requirements-detectron.lock"
else
  nice -n 19 "$VENV/bin/pip" install -q --extra-index-url "$TORCH_INDEX" --require-hashes -r "$HERE/requirements-detectron.lock"
fi
build_detectron
