#!/usr/bin/env bash
# Inside the recon-slam2d image: Cartographer's offline node on one bag, with
# cartographer_ros's published 2-D configuration pr2.lua unchanged, then its final
# trajectory as TUM (exporters/pbstream_to_tum).
#
#   cartographer_offline.sh BAG OUT_DIR NAME [EXPORTERS_BUILD_DIR [VARIANT.lua]]
#   cartographer_offline.sh --check        (the tools this needs are in the image)
#
# VARIANT.lua (ungated sensitivity runs only): a file of cartographer_variants/ that
# includes pr2.lua and overrides one option; both are copied into
# OUT_DIR/NAME.config/, which becomes the configuration directory.
#
# pr2.lua, because it is the published configuration for what the Freiburg robots
# are: a wheeled base with one planar LaserScan and no IMU (use_imu_data = false),
# tracking the robot base (tracking_frame = published_frame = "base_footprint",
# the frame the benchmark's relations are in). backpack_2d.lua needs multi-echo
# scans and an IMU (TRAJECTORY_BUILDER_2D.use_imu_data defaults to true);
# revo_lds.lua is for the 6 m Revo LDS (max_range 8 m) and tracks the laser frame.
# Writes OUT_DIR/NAME.{pbstream,tum}, the offline node's log, a copy of the config
# and NAME.cartographer.json (command, wall time).
set -euo pipefail
CFG_DIR=/opt/ros/humble/share/cartographer_ros/configuration_files
CFG=pr2.lua
set +u; source /opt/ros/humble/setup.bash; set -u

if [ "${1:-}" = "--check" ]; then
  [ -f "$CFG_DIR/$CFG" ] || { echo "no $CFG_DIR/$CFG" >&2; exit 1; }
  [[ "$(ros2 pkg executables cartographer_ros)" == *cartographer_offline_node* ]] || { echo "no cartographer_offline_node" >&2; exit 1; }
  command -v cartographer_compute_relations_metrics > /dev/null || { echo "no cartographer_compute_relations_metrics" >&2; exit 1; }
  echo "cartographer_offline.sh check: OK"
  exit 0
fi

bag=${1:?bag}; out=${2:?out dir}; name=${3:?name}; build=${4:-/build}; variant=${5:-}
mkdir -p "$out"
export ROS_LOCALHOST_ONLY=1 ROS_HOME=/tmp/ros-home ROS_LOG_DIR="$out/ros-log-$name-cartographer"
cp "$CFG_DIR/$CFG" "$out/$name.config.$CFG"
use_dir=$CFG_DIR; use_cfg=$CFG; what="cartographer_ros configuration_files/$CFG (unchanged)"
if [ -n "$variant" ]; then
  use_dir="$out/$name.config"; use_cfg=$(basename "$variant")
  mkdir -p "$use_dir"
  cp "$CFG_DIR/$CFG" "$variant" "$use_dir/"
  what="UNGATED VARIANT $use_cfg (includes cartographer_ros $CFG)"
fi
cmd=(ros2 run cartographer_ros cartographer_offline_node -configuration_directory "$use_dir" -configuration_basenames "$use_cfg"
     -bag_filenames "$bag" -save_state_filename "$out/$name.pbstream")
# The container's CPU time (cgroup v2 cpu.stat usage_usec): the node's every thread.
cpu_us() { awk '/^usage_usec/{print $2}' /sys/fs/cgroup/cpu.stat 2> /dev/null || echo 0; }
t0=$(date +%s.%N); c0=$(cpu_us)
"${cmd[@]}" > "$out/$name.cartographer.log" 2>&1
t1=$(date +%s.%N); c1=$(cpu_us)
"$build/pbstream_to_tum" "$out/$name.pbstream" "$out/$name.tum" | tail -1
nodes=$(grep -c . "$out/$name.tum")
printf '{"system": "cartographer", "config": "%s", "command": "%s", "wall_s": %s, "container_cpu_s": %s, "trajectory_nodes": %s}\n' \
  "$what" "${cmd[*]}" "$(awk -v a="$t0" -v b="$t1" 'BEGIN{print b-a}')" "$(awk -v a="$c0" -v b="$c1" 'BEGIN{print (b-a)/1e6}')" "$nodes" > "$out/$name.cartographer.json"
