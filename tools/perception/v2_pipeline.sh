#!/usr/bin/env bash
# VigilNet v2, stage by stage (perception/README.md "VigilNet v2"): the job to
# re-run whenever the renderer changes (e.g. SCENE's room meshes).
#
#   tools/perception/v2_pipeline.sh STAGE...      run stages in order
#   tools/perception/v2_pipeline.sh --check       self-test (paths, tools; runs nothing)
#
# Stages:
#   build      the lab binaries (CARGO_TARGET_DIR=code/target-perc)
#   data       dataset v2 (16k/2k/2k) + its sha256 manifest
#   train      VigilNet2, 40 epochs (resumes from runs-v2/vigilnet2/last.pt)
#   export     FP32 + INT8 into perception/models-v2
#   episodes   validation and test episodes (70 each, v2 kinds; cached; the test
#              set seeded from TEST_SEED_BASE, as the test run takes it)
#   validate   one validation round with the current defaults:
#              ROUND=n -> docs/results/perception_v2_validation_round<n>.md
#              (choosing and freezing rules from it is a decision, not this script)
#   test       the one test run, perception/README.md's step 5 as published (the
#              product's models in perception/models, both variants, UR Fall)
#              -> docs/results/perception_v2.md
#   regress    the night-fall regression (audit B-12) with the v2 INT8 model
#
# --check also holds the test stage's arguments (TEST_ARGS) to step 5's command
# in perception/README.md, word for word.
#
# A new renderer means new data: move the old data-v2, runs-v2/vigilnet2 and
# models-v2 aside first (this script never deletes), e.g. with a date suffix.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
CODE="$ROOT/code"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$CODE/target-perc}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
PY="${PY:-$HOME/tools/venvs/vigil-perception/bin/python}"
BIN="$CARGO_TARGET_DIR/release"
THREADS="${RAYON_NUM_THREADS:-8}"
EPISODES=70
# The published test set's seeds (docs/results/perception_m1_test_registration.md: step 5's
# `--test-seed-base`); the validation episodes keep their own.
TEST_SEED_BASE=20000
# Step 5, run from code/ (perception/README.md): the shipped models, M1's training curves.
TEST_ARGS=(--kinds v2 --test-layout v2 --episodes $EPISODES --test-seed-base $TEST_SEED_BASE
  --data ../perception/data-v2
  --models ../perception/models/vigilnet_fp32.onnx,../perception/models/vigilnet_int8.onnx
  --curves ../perception/runs-leaf/vigilnet2/curves.json --real ../perception/real/urfall/prepared
  --out-json ../perception/models/perception_eval.json --out-md ../docs/results/perception_v2.md)

fail() { echo "ERROR: $*" >&2; exit 1; }
log() { echo "== $*"; }

run_stage() {
  case "$1" in
    build)
      (cd "$CODE" && "$CARGO" build --release -q -p vigil-perception-lab --bins) ;;
    data)
      [ -e "$ROOT/perception/data-v2/train" ] && fail "perception/data-v2 exists: move it aside first"
      (cd "$CODE" && RAYON_NUM_THREADS=$THREADS "$BIN/vigil_perception_data" --out ../perception/data-v2 \
        --scatter 0.5 --test-layout v2 --classes v2 --preview 12)
      (cd "$CODE" && "$BIN/vigil_perception_data" --out ../perception/data-v2 \
        --manifest ../perception/runs-v2/data-v2.manifest.json) ;;
    train)
      "$PY" "$ROOT/perception/train.py" --arch v2 --data "$ROOT/perception/data-v2" \
        --out "$ROOT/perception/runs-v2/vigilnet2" --epochs 40 --batch 64 --workers 8 ;;
    export)
      "$PY" "$ROOT/perception/export.py" --ckpt "$ROOT/perception/runs-v2/vigilnet2/best.pt" \
        --data "$ROOT/perception/data-v2" --out "$ROOT/perception/models-v2" ;;
    episodes)
      (cd "$CODE" && RAYON_NUM_THREADS=$THREADS "$BIN/vigil_perception_eval" --prepare-episodes --set val \
        --kinds v2 --test-layout v2 --episodes $EPISODES --data ../perception/data-v2)
      (cd "$CODE" && RAYON_NUM_THREADS=$THREADS "$BIN/vigil_perception_eval" --prepare-episodes --set test \
        --kinds v2 --test-layout v2 --episodes $EPISODES --test-seed-base $TEST_SEED_BASE --data ../perception/data-v2) ;;
    validate)
      [ -n "${ROUND:-}" ] || fail "validate needs ROUND=n"
      (cd "$CODE" && RAYON_NUM_THREADS=$THREADS "$BIN/vigil_perception_eval" --validate --kinds v2 \
        --episodes $EPISODES --data ../perception/data-v2 --models ../perception/models-v2/vigilnet_int8.onnx \
        --out-md "../docs/results/perception_v2_validation_round$ROUND.md" \
        --out-json "../perception/models-v2/perception_v2_validation_round$ROUND.json") ;;
    test)
      (cd "$CODE" && RAYON_NUM_THREADS=$THREADS "$BIN/vigil_perception_eval" "${TEST_ARGS[@]}") ;;
    regress)
      (cd "$CODE" && VIGIL_MODEL=../perception/models-v2/vigilnet_int8.onnx "$CARGO" test --release \
        -p vigil-perception-lab --test night_fall -- --ignored --nocapture) ;;
    *) fail "unknown stage $1 (see the header)" ;;
  esac
}

if [ "${1:-}" = "--check" ]; then
  bash -n "$0" || fail "syntax"
  [ -x "$CARGO" ] || fail "cargo not found at $CARGO"
  [ -x "$PY" ] || fail "python not found at $PY"
  for f in perception/train.py perception/export.py perception/dataset.py code/crates/vigil-perception-lab/tests/night_fall.rs; do
    [ -e "$ROOT/$f" ] || fail "missing $f"
  done
  ( run_stage nonsense ) 2>/dev/null && fail "an unknown stage was accepted"
  step5="| 5. Test, once | \`(cd code && \$E/vigil_perception_eval ${TEST_ARGS[*]})\` |"
  grep -qxF -- "$step5" "$ROOT/perception/README.md" || fail "the test stage is not perception/README.md's step 5: $step5"
  echo "check: OK"
  exit 0
fi

[ $# -gt 0 ] || fail "give stages (see the header)"
for s in "$@"; do
  log "$s"
  run_stage "$s"
done
log "done: $*"
