#!/usr/bin/env bash
# ipa_room_segmentation for S1, in the official ROS Noetic image (Dockerfile here).
#
#   RECON_DIR=<code/target-recon> run.sh build            image, catkin workspace, pr_check; provenance
#   RECON_DIR=... run.sh selftest                          ipa_container.py and pr_check self-tests, in the image
#   RECON_DIR=... run.sh decode                            maps and ground truths as ipa reads them -> ipa/decoded
#   RECON_DIR=... run.sh segment [ALGOS] [MAPS] [ARGS...]  the action server on every map -> ipa/seg/<algorithm>
#                                                          (ARGS: ipa_container.py segment's --resolution, --override)
#   RECON_DIR=... run.sh prcheck SET_DIR OUT.jsonl         ipa's computePrecisionRecall on SET_DIR/<map>.pgm
#   run.sh --check                                         self-test of this script (no Docker)
#
# Layout: $RECON_DIR/src/ipa_coverage_planning (pinned clone, mounted read-only),
# $RECON_DIR/runs/structure (mounted at /out): ipa/ws (build), ipa/decoded, ipa/seg,
# ipa/provenance, ipa/logs. SET_DIR is relative to runs/structure.
#
# Another map set (Amendment 4: the CubiCasa5K test rasters), drawn as ipa's maps are
# (<name>.png, <name>_gt_segmentation.png): MAPSET=<set> MAPSET_DIR=<host dir of the PNGs>,
# with runs/structure/<set>/names.txt listing the maps. decode, segment and prcheck then read
# MAPSET_DIR (mounted read-only at /maps) and write runs/structure/<set>/ipa/{decoded,seg,logs}.
# Containers are named recon-structure-ipa-<step>, run as the calling user, never with
# --gpus, without network except for the image build, on IPA_THREADS CPUs (default 2) at nice 19.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
TOOLS="$(cd "$HERE/.." && pwd)"
IMAGE_REPO=recon-structure-ipa
# CPUs and OpenMP threads per container [the load rule: 1 or 2]; the methods and settings do not depend on it.
THREADS="${IPA_THREADS:-2}"
[[ "$THREADS" =~ ^[12]$ ]] || { echo "run.sh: IPA_THREADS must be 1 or 2" >&2; exit 1; }

fail() { echo "run.sh: $*" >&2; exit 1; }

image_tag() { echo "$IMAGE_REPO:$(sha256sum "$HERE/Dockerfile" | cut -c1-12)"; }

# docker run for one step: $1 the step name, the rest the command inside.
in_image() {
  local step="$1"; shift
  local src="$RECON_DIR/src/ipa_coverage_planning"
  local out="$RECON_DIR/runs/structure"
  local maps=()
  [ -z "${MAPSET_DIR:-}" ] || maps=(-v "$MAPSET_DIR:/maps:ro")
  mkdir -p "$out/ipa/ws/src/ipa_coverage_planning" "$out/ipa/home"
  nice -n 19 docker run --rm --name "recon-structure-ipa-$step" --network none --cpus "$THREADS" \
    --user "$(id -u):$(id -g)" -e HOME=/out/ipa/home -e ROS_HOME=/out/ipa/home/.ros \
    -e OMP_NUM_THREADS="$THREADS" -e CUDA_VISIBLE_DEVICES= \
    -v "$out:/out" -v "$out/ipa/ws:/ws" "${maps[@]}" \
    -v "$src:/ws/src/ipa_coverage_planning:ro" -v "$TOOLS:/tools:ro" \
    "$(image_tag)" bash -c "source /opt/ros/noetic/setup.bash && $*"
}

PKG=/ws/src/ipa_coverage_planning/ipa_room_segmentation

# The map set's paths inside the image (ipa's own 40 by default): MAPS_IN, NAMES_ARG, SET_OUT (/out/...),
# SET_HOST (its host directory) and the container-name suffix SUFFIX.
mapset() {
  local set="${MAPSET:-ipa}"
  # Each map's and ground truth's file under the set's directory ({name}: the map's name); the sim
  # apartments keep theirs as <site>/map.pgm and <site>/gt_segmentation.pgm. An empty GT pattern
  # (MAPSET_GT_PATTERN=) decodes the maps only.
  MAP_PATTERN="${MAPSET_MAP_PATTERN:-{name\}.png}" GT_PATTERN="${MAPSET_GT_PATTERN-{name\}_gt_segmentation.png}"
  [[ "$MAP_PATTERN" == *"{name}"* ]] || fail "MAPSET_MAP_PATTERN needs {name}"
  [[ -z "$GT_PATTERN" || "$GT_PATTERN" == *"{name}"* ]] || fail "MAPSET_GT_PATTERN needs {name}"
  [[ "$MAP_PATTERN$GT_PATTERN" =~ ^[A-Za-z0-9_./{}-]*$ ]] || fail "patterns: letters, digits, _ . / - and {name} only"
  if [ "$set" = ipa ]; then
    MAPS_IN=$PKG/common/files/test_maps NAMES_ARG="" SET_OUT=/out/ipa SET_HOST="$RECON_DIR/runs/structure/ipa" SUFFIX=""
    return
  fi
  [[ "$set" =~ ^[a-z0-9_-]+$ ]] || fail "MAPSET $set"
  [ -d "${MAPSET_DIR:-}" ] || fail "MAPSET=$set needs MAPSET_DIR, the directory of its PNGs"
  [ -f "$RECON_DIR/runs/structure/$set/names.txt" ] || fail "no runs/structure/$set/names.txt"
  MAPS_IN=/maps NAMES_ARG="--names /out/$set/names.txt" SET_OUT=/out/$set/ipa SET_HOST="$RECON_DIR/runs/structure/$set/ipa" SUFFIX="-$set"
}

cmd_build() {
  local out="$RECON_DIR/runs/structure/ipa"
  mkdir -p "$out/provenance" "$out/logs"
  nice -n 19 docker build -t "$(image_tag)" - < "$HERE/Dockerfile" > "$out/logs/docker-build.log" 2>&1 \
    || { tail -20 "$out/logs/docker-build.log"; fail "docker build failed"; }
  docker image inspect "$(image_tag)" --format '{{.Id}}' > "$out/provenance/image-id.txt"
  docker image inspect ros:noetic --format '{{index .RepoDigests 0}}' > "$out/provenance/base-image.txt"
  git -C "$RECON_DIR/src/ipa_coverage_planning" rev-parse HEAD > "$out/provenance/ipa-commit.txt"
  in_image build "dpkg-query -W -f '\${Package} \${Version}\n' > /out/ipa/provenance/dpkg.txt \
    && cd /ws && nice -n 19 catkin_make -DCATKIN_WHITELIST_PACKAGES='ipa_building_msgs;ipa_room_segmentation' \
       -DCMAKE_BUILD_TYPE=Release -j2 \
    && nice -n 19 g++ -O2 -std=c++11 -I$PKG/common/include -I/opt/ros/noetic/include \$(pkg-config --cflags opencv4) \
       /tools/ipa/pr_check.cpp $PKG/common/src/evaluation_segmentation.cpp -o /ws/pr_check \$(pkg-config --libs opencv4)" \
    > "$out/logs/catkin-build.log" 2>&1 || { tail -30 "$out/logs/catkin-build.log"; fail "workspace build failed"; }
  echo "built $(image_tag) and $out/ws (logs in $out/logs)"
}

cmd_selftest() {
  in_image selftest "python3 -I /tools/ipa/ipa_container.py --self-test && /ws/pr_check --self-test"
}

cmd_decode() {
  mapset
  in_image "decode$SUFFIX" "python3 -I /tools/ipa/ipa_container.py decode --maps $MAPS_IN --out $SET_OUT/decoded $NAMES_ARG \
    --map-pattern '$MAP_PATTERN' --gt-pattern '$GT_PATTERN'"
}

cmd_segment() {
  local algos="${1:-1,2,3}" maps="${2:-}"
  shift $(( $# < 2 ? $# : 2 ))
  # Further arguments go to ipa_container.py segment (--resolution M, --override ALGO:PARAM=VALUE).
  local extra="$*"
  [[ "$extra" =~ ^[A-Za-z0-9_:=.\ -]*$ ]] || fail "segment arguments: $extra"
  mapset
  mkdir -p "$SET_HOST/logs"
  in_image "segment$SUFFIX" "source /ws/devel/setup.bash && export ROS_MASTER_URI=http://localhost:11311 ROS_HOSTNAME=localhost \
    && (nice -n 19 roslaunch ipa_room_segmentation room_segmentation_action_server.launch > $SET_OUT/logs/server.log 2>&1 &) \
    && nice -n 19 python3 -I /tools/ipa/ipa_container.py segment --decoded $SET_OUT/decoded --out $SET_OUT/seg \
         --ros-path /ws/devel/lib/python3/dist-packages --algorithms '$algos' --maps '$maps' $NAMES_ARG $extra" \
    2>&1 | tee -a "$SET_HOST/logs/segment.log"
}

cmd_prcheck() {
  local set="${1:?prcheck needs SET_DIR (relative to runs/structure)}" dest="${2:?prcheck needs OUT.jsonl}"
  local maps
  mapset
  if [ "${MAPSET:-ipa}" = ipa ]; then
    maps=$(python3 -I "$TOOLS/ipa_maps.py" --list)
  else
    maps=$(tr '\n' ' ' < "$RECON_DIR/runs/structure/$MAPSET/names.txt")
  fi
  [ -n "$maps" ] || fail "cannot read the map list"
  [ -n "$GT_PATTERN" ] || fail "prcheck needs a ground-truth pattern"
  local gt_head="${GT_PATTERN%%\{name\}*}" gt_tail="${GT_PATTERN#*\{name\}}"
  local script="set -e; for m in $maps; do p=\${m%_furnitures}; f=/out/$set/\$m.pgm; \
    if [ -f \$f ]; then printf '{\"map\": \"%s\", \"official\": %s}\n' \$m \"\$(/ws/pr_check '$MAPS_IN/$gt_head'\${p}'$gt_tail' \$f)\"; fi; done"
  in_image "prcheck$SUFFIX" "$script" > "$dest"
  echo "wrote $(wc -l < "$dest") rows to $dest"
}

self_check() {
  bash -n "$0" || fail "syntax"
  grep -q '^FROM ros:noetic@sha256:[0-9a-f]\{64\}$' "$HERE/Dockerfile" || fail "the Dockerfile's base is not ros:noetic pinned by digest"
  # Every container this script starts is named recon-structure-*, read-only on the source, no GPU.
  ! grep -E 'docker (run|build|create).*--gpus' "$0" | grep -v "grep -E" > /dev/null || fail "a docker command passes --gpus"
  [ "$(grep -cE '^[^#]*docker run --' "$0")" = 1 ] || fail "docker run outside in_image (one place names and mounts every container)"
  grep -q -- '--name "recon-structure-ipa-$step"' "$0" || fail "containers not named recon-structure-ipa-<step>"
  grep -q ':/ws/src/ipa_coverage_planning:ro"' "$0" || fail "source not mounted read-only"
  [[ "$(image_tag)" =~ ^recon-structure-ipa:[0-9a-f]{12}$ ]] || fail "image tag $(image_tag)"
  # Another map set's PNGs are mounted read-only, and a set needs its directory and names.
  grep -q '"$MAPSET_DIR:/maps:ro"' "$0" || fail "a map set's directory is not mounted read-only"
  ( MAPSET="bad set" RECON_DIR=/nonexistent mapset ) 2> /dev/null && fail "mapset took a bad name"
  ( MAPSET=cubicasa MAPSET_DIR= RECON_DIR=/nonexistent mapset ) 2> /dev/null && fail "mapset ran without MAPSET_DIR"
  ( MAPSET=ipa RECON_DIR=/r; mapset; [ "$MAPS_IN" = "$PKG/common/files/test_maps" ] && [ -z "$NAMES_ARG" ] ) || fail "ipa's default set"
  ( unset MAPSET_MAP_PATTERN MAPSET_GT_PATTERN; MAPSET=ipa RECON_DIR=/r; mapset; [ "$MAP_PATTERN" = "{name}.png" ] && [ "$GT_PATTERN" = "{name}_gt_segmentation.png" ] ) || fail "default patterns"
  ( MAPSET=ipa RECON_DIR=/r MAPSET_GT_PATTERN=; mapset; [ -z "$GT_PATTERN" ] ) || fail "an empty GT pattern decodes maps only"
  ( MAPSET=ipa RECON_DIR=/r MAPSET_MAP_PATTERN='map.pgm'; mapset ) 2> /dev/null && fail "a pattern without {name} was taken"
  ( MAPSET=ipa RECON_DIR=/r MAPSET_GT_PATTERN='{name}/x;rm'; mapset ) 2> /dev/null && fail "a pattern with shell characters was taken"
  echo "check: OK"
}

case "${1:-}" in
  --check) self_check; exit 0 ;;
  build|selftest|decode|segment|prcheck) ;;
  *) sed -n '2,15p' "$0"; exit 2 ;;
esac
: "${RECON_DIR:?set RECON_DIR to code/target-recon}"
[ -d "$RECON_DIR/src/ipa_coverage_planning" ] || fail "no clone at $RECON_DIR/src/ipa_coverage_planning"
step="$1"; shift
"cmd_$step" "$@"
