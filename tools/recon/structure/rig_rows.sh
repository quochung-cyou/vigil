#!/usr/bin/env bash
# The ARKitScenes robot-rig rows' scoring, one light job at a time (one thread, nice 19, no GPU):
#
#   RECON_DIR=<code/target-recon> rig_rows.sh one-room   Amendment 4's ARKitScenes check: both room steps on
#                                                        every kept scan's robot-rig occupancy, started at the
#                                                        robot's start (rows) and at S1's rule (beside); scored
#                                                        by one_room.py -> runs/structure/arkit-rig-one-room/
#   RECON_DIR=<code/target-recon> rig_rows.sh o1r1       Amendment 2 A2.1's "robot rig, rendered" O1 and R1 rows,
#                                                        the handheld rows' scorers and settings on the rig's
#                                                        sitemaps -> runs/objects/o1/arkit_rig_robot_*.json
#   rig_rows.sh --check                                  self-test (no runs)
#
# The scans: runs/arkitscenes/handheld_order.txt, in its order, kept where the rig queue wrote the
# scan's robot/run/gap.json (EXPECT_SCANS of them, else it stops). Every step's binary is checked
# against its sha256 first, and every output gets its inputs' sha256 beside it (hash_inputs.py).
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
fail() { echo "rig_rows.sh: $*" >&2; exit 1; }

EXPECT_SCANS="${EXPECT_SCANS:-523}"
# name|binary (relative to RECON_DIR)|sha256
STEPS=(
  "today|runs/impl/bin-impl04/vigil_recon_rooms|eeda1107b36dee5884f4ed14258ccb24c29b37ec85b90a648f07fa8faa15369f"
  "held|runs/impl/bin-patch02/vigil_recon_rooms|30a57deb41505a6094c373d69e92dc98cb0fd92c835073aa0feea5e25a2211da"
)
# The rig rows' product build: the handheld rows' (build-head's vigil_recon_eval, the old integrator).
PRODUCT_BIN="build-head/release/vigil_recon_eval"
PRODUCT_SHA="cc65baff68c4013ea08c42c146424848fc6a6745726b6bd0ca979b4a88c8b9c5"
PRODUCT_NOTE="vigil-mapping at 79efba0 (Phase 1); rig rows run by wt-rigq's tools at 2781286f"
# Six rows predate the queue (the 11-14 preview, 79efba0+diff, no steps/ record). RECON-EVAL re-ran them
# with the queue's command into RERUN_ROOT; every output file is byte-identical to the row (the runs-root
# path aside, COMPARE), so the rows are scored in place and the re-run's step records are their provenance.
RERUN_ROOT="runs-rig6-2781286"
RERUN_SCANS="41125756 41159503 42446049 42446533 42446535 42897528"
RERUN_COMPARE_SHA="c5d70a57242d0e41d3ef722b1e2a98dbc8bfda1ade8c7e3e147fc3fa04b45456"
RERUN_NOTE="rows $RERUN_SCANS: provenance $RERUN_ROOT/rig/arkitscenes/<id>/robot/run/steps/ (the queue's command re-run; outputs byte-identical, $RERUN_ROOT/compare-summary.txt)"

py() { CUDA_VISIBLE_DEVICES= OMP_NUM_THREADS=1 MKL_NUM_THREADS=1 nice -n 19 "$RECON_DIR/venv/bin/python" -I "$@"; }

check_sha() {  # path sha256
  [ -f "$1" ] || fail "$1: no such file"
  local got
  got=$(sha256sum "$1" | cut -d' ' -f1)
  [ "$got" = "$2" ] || fail "$1: sha256 $got, expected $2"
}

kept_scans() {  # order_file rig_root -> the scans with robot/run/gap.json, in order
  local s
  while read -r s; do
    [ -n "$s" ] && [ -f "$2/$s/robot/run/gap.json" ] && echo "$s"
  done < "$1"
  return 0
}

setup() {
  [ -n "${RECON_DIR:-}" ] && [ -d "$RECON_DIR/runs" ] || fail "RECON_DIR must be code/target-recon"
  RIG="$RECON_DIR/runs/rig/arkitscenes"
  RUN_T="$RIG/{scan}/robot/run"
  SCANS="$RECON_DIR/runs/structure/arkit-rig-one-room/scans.txt"
  mkdir -p "$(dirname "$SCANS")"
  kept_scans "$RECON_DIR/runs/arkitscenes/handheld_order.txt" "$RIG" > "$SCANS"
  [ "$(wc -l < "$SCANS")" -eq "$EXPECT_SCANS" ] || fail "$(wc -l < "$SCANS") kept scans, expected $EXPECT_SCANS"
  check_sha "$RECON_DIR/$RERUN_ROOT/compare-summary.txt" "$RERUN_COMPARE_SHA"
  local s
  for s in $RERUN_SCANS; do
    [ -f "$RECON_DIR/$RERUN_ROOT/rig/arkitscenes/$s/robot/run/steps/product.json" ] || fail "$s: no re-run step record"
  done
  # Each row's step record: the queue's own, or for the six the re-run's (hash_inputs names the missing).
  PROVENANCE=(--template "steps=$RUN_T/steps/product.json"
              --template "rerun_steps=$RECON_DIR/$RERUN_ROOT/rig/arkitscenes/{scan}/robot/run/steps/product.json"
              --file "rerun_compare=$RECON_DIR/$RERUN_ROOT/compare-summary.txt")
}

cmd_one_room() {
  setup
  local e="$RECON_DIR/runs/structure/arkit-rig-one-room" sets=() spec name bin sha
  cd "$HERE"
  py one_room.py starts --scans-file "$SCANS" --run-template "$RUN_T" --path-template "$RIG/{scan}/path.json" \
    --res 0.04 --out "$e/starts"
  for spec in "${STEPS[@]}"; do
    IFS='|' read -r name bin sha <<< "$spec"
    check_sha "$RECON_DIR/$bin" "$sha"
    py ipa_rooms.py ours --bin "$RECON_DIR/$bin" --map-template "$RIG/{name}/robot/run/ours_occupancy.pgm" --res 0.04 \
      --names-file "$e/starts/names.txt" --origin-rule dock --dock-template "$e/starts/{name}.json" --out "$e/${name}_start" > "$e/${name}_start.log"
    py ipa_rooms.py ours --bin "$RECON_DIR/$bin" --map-template "$RIG/{name}/robot/run/ours_occupancy.pgm" --res 0.04 \
      --names-file "$e/starts/names.txt" --origin-rule s1 --out "$e/${name}_s1" > "$e/${name}_s1.log"
    sets+=(--set "$name=$e/${name}_start" --set "${name}_s1=$e/${name}_s1")
  done
  py one_room.py score --scans-file "$e/starts/names.txt" --run-template "$RUN_T" "${sets[@]}" \
    --label "arkitscenes robot rig, rendered (Amendment 2 A2.1): Amendment 4's one room in, one room out" \
    --note "rig_product_bin=$PRODUCT_BIN" --note "rig_product_bin_sha256=$PRODUCT_SHA" --note "rig_product=$PRODUCT_NOTE" --note "rerun=$RERUN_NOTE" \
    --out "$e/one_room.json"
  py hash_inputs.py --scans-file "$SCANS" --template "occupancy=$RUN_T/ours_occupancy.pgm" \
    --template "sitemap=$RUN_T/ours_sitemap.json" --template "run=$RUN_T/ours_run.json" --template "path=$RIG/{scan}/path.json" "${PROVENANCE[@]}" \
    --file "one_room.py=$HERE/one_room.py" --file "ipa_rooms.py=$HERE/ipa_rooms.py" --file "rig_rows.sh=$HERE/rig_rows.sh" \
    --output "$e/one_room.json" --out "$e/inputs.json"
}

cmd_o1r1() {
  setup
  local o="$RECON_DIR/runs/objects/o1" gt="$RECON_DIR/runs/objects/arkit-gt-final"
  local label="arkitscenes robot rig, rendered (Amendment 2 A2.1), $EXPECT_SCANS of 549 Validation scans (Phase-1 product build)"
  local notes=(--note "bin=$PRODUCT_BIN" --note "bin_sha256=$PRODUCT_SHA" --note "product=$PRODUCT_NOTE" --note "rerun=$RERUN_NOTE")
  check_sha "$RECON_DIR/$PRODUCT_BIN" "$PRODUCT_SHA"
  cd "$HERE"
  py score_objects.py --label "$label" --scans-file "$RECON_DIR/runs/arkitscenes/handheld_order.txt" \
    --gt-template "$gt/{scan}/gt.json" --ours-template "$RUN_T/ours_sitemap.json" "${notes[@]}" --out "$o/arkit_rig_robot_523.json" > /dev/null
  py score_r1.py --label "$label" --gt "$gt" --sitemap "$RUN_T/ours_sitemap.json" "${notes[@]}" --out "$o/arkit_r1_rig_robot.json" > /dev/null
  py hash_inputs.py --scans-file "$RECON_DIR/runs/arkitscenes/handheld_order.txt" --template "gt=$gt/{scan}/gt.json" \
    --template "sitemap=$RUN_T/ours_sitemap.json" --file "score_objects.py=$HERE/score_objects.py" --file "score_r1.py=$HERE/score_r1.py" \
    --file "gt_summary=$gt/summary.json" --file "rig_rows.sh=$HERE/rig_rows.sh" "${PROVENANCE[@]}" \
    --output "$o/arkit_rig_robot_523.json" --output "$o/arkit_r1_rig_robot.json" --out "$o/arkit_rig_robot_inputs.json"
}

self_check() {
  bash -n "$0" || fail "syntax"
  local t
  t=$(mktemp -d)
  mkdir -p "$t/rig/a/robot/run" "$t/rig/c/robot/run" "$t/rig/b"
  touch "$t/rig/a/robot/run/gap.json" "$t/rig/c/robot/run/gap.json"
  printf 'c\nb\na\n\n' > "$t/order.txt"
  [ "$(kept_scans "$t/order.txt" "$t/rig" | tr '\n' ' ')" = "c a " ] || fail "kept_scans keeps the order and drops scans without gap.json"
  printf 'x' > "$t/f"
  check_sha "$t/f" "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881"
  ( check_sha "$t/f" "0000" ) 2> /dev/null && fail "check_sha took a wrong sha256"
  ( RECON_DIR=/nonexistent setup ) 2> /dev/null && fail "setup ran without RECON_DIR"
  for spec in "${STEPS[@]}"; do
    [[ "$spec" =~ ^[a-z]+\|runs/impl/[a-z0-9-]+/vigil_recon_rooms\|[0-9a-f]{64}$ ]] || fail "step $spec"
  done
  [ "$(echo $RERUN_SCANS | wc -w)" -eq 6 ] && [[ "$RERUN_COMPARE_SHA" =~ ^[0-9a-f]{64}$ ]] || fail "the six re-run rows"
  echo "rig_rows.sh: self-check ok (temp dir $t)"
}

case "${1:-}" in
  one-room) cmd_one_room ;;
  o1r1) cmd_o1r1 ;;
  --check) self_check ;;
  *) fail "usage: rig_rows.sh one-room | o1r1 | --check" ;;
esac
