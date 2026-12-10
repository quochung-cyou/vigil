#!/usr/bin/env bash
# The O1 detector baseline in Amendment 5's scope, one process at a time (2 threads, nice 19, no GPU),
# resumable: every step is maskrcnn_run.py, which skips scans with boxes.json and resumes a scan at
# its first frame without masks. Scans whose frames_used.json is not there yet are skipped and named
# in <out>/run.json; run this again once they land.
#
#   RECON_DIR=<code/target-recon> run_baseline.sh run       Replica (8 scenes, native, every 3rd keyframe),
#                                                          ARKitScenes' 40 seeded scans (native, every 3rd),
#                                                          the first 10 of them at 800 px (every 3rd)
#   run_baseline.sh --check                                self-test (no runs)
#
# Detach it so it outlives the shell that starts it:
#   RECON_DIR=... setsid nohup run_baseline.sh run > runs/objects/maskrcnn/baseline.log 2>&1 < /dev/null &
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
fail() { echo "run_baseline.sh: $*" >&2; exit 1; }

# name|scale|scans file (runs/objects/o1/)|manifest template|frames template (relative to runs/)
STEPS=(
  "replica-native-every3|native|replica_scenes.txt|recon/replica-renders/{scan}/manifest.json|recon/replica-renders/{scan}/gt/keyframes/frames_used.json"
  "arkit-native-every3|native|arkit_seeded40.txt|recon/arkitscenes/{scan}/manifest.json|recon/arkitscenes/{scan}/gt/keyframes/frames_used.json"
  "arkit-800-every3|800|arkit_first10.txt|recon/arkitscenes/{scan}/manifest.json|recon/arkitscenes/{scan}/gt/keyframes/frames_used.json"
)

self_check() {
  bash -n "$0" || fail "syntax"
  [ "${#STEPS[@]}" = 3 ] || fail "three steps"
  for s in "${STEPS[@]}"; do
    IFS='|' read -r name scale list man frames <<< "$s"
    [[ "$scale" =~ ^(native|800)$ ]] || fail "$name: scale $scale"
    [[ "$man" == *"{scan}"* && "$frames" == *"{scan}"* ]] || fail "$name: templates need {scan}"
  done
  grep -q -- '--every 3' "$0" || fail "Amendment 5 runs every 3rd keyframe"
  [ -f "$HERE/maskrcnn_run.py" ] || fail "no maskrcnn_run.py"
  echo "check: OK"
}

case "${1:-}" in
  --check) self_check; exit 0 ;;
  run) ;;
  *) sed -n '2,13p' "$0"; exit 2 ;;
esac
: "${RECON_DIR:?set RECON_DIR to code/target-recon}"
R="$RECON_DIR"
export CUDA_VISIBLE_DEVICES= OMP_NUM_THREADS=2 MKL_NUM_THREADS=2
for s in "${STEPS[@]}"; do
  IFS='|' read -r name scale list man frames <<< "$s"
  echo "== $name ($scale) $(date -u +%FT%TZ)"
  nice -n 19 "$R/venv/bin/python" -I "$HERE/maskrcnn_run.py" --det-python "$R/venv-detectron/bin/python" \
    --config "$R/src/detectron2/configs/COCO-InstanceSegmentation/mask_rcnn_R_50_FPN_3x.yaml" \
    --weights "$R/runs/objects/weights/model_final_f10217.pkl" --scale "$scale" --every 3 --threads 2 \
    --scans-file "$R/runs/objects/o1/$list" --manifest-template "$R/runs/$man" --frames-template "$R/runs/$frames" \
    --out-root "$R/runs/objects/maskrcnn/$name"
done
echo "== done $(date -u +%FT%TZ)"
