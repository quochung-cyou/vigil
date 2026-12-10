#!/usr/bin/env bash
# Inside the recon-slam2d image: slam_toolbox on one bag as its published offline
# launch runs it (launch/offline_launch.py: sync_slam_toolbox_node, node name
# slam_toolbox, config/mapper_params_offline.yaml unchanged), the bag played at
# RATE with its clock; then the graph serialised (/slam_toolbox/serialize_map) and
# every scan in it written as TUM (exporters/posegraph_to_tum).
#
#   slam_toolbox_offline.sh BAG OUT_DIR NAME [RATE] [EXPORTERS_BUILD_DIR]
#   slam_toolbox_offline.sh --check
#
# The one setting added to the launch is use_sim_time = true, so the node runs on
# the bag's clock (the package's own online_sync_launch.py sets it, default 'true');
# it is ROS's clock source, not a mapping parameter. The synchronous node queues
# every scan that passes its travel and time filters and processes them in order,
# so the play rate decides only how long the run takes. After the bag ends the
# graph is serialised again every 15 s until two serialisations hold the same
# number of scans (the queue has drained), at most 40 times.
set -euo pipefail
PARAMS=/opt/ros/humble/share/slam_toolbox/config/mapper_params_offline.yaml
set +u; source /opt/ros/humble/setup.bash; set -u

if [ "${1:-}" = "--check" ]; then
  [ -f "$PARAMS" ] || { echo "no $PARAMS" >&2; exit 1; }
  [[ "$(ros2 pkg executables slam_toolbox)" == *sync_slam_toolbox_node* ]] || { echo "no sync_slam_toolbox_node" >&2; exit 1; }
  grep -q "sync_slam_toolbox_node" /opt/ros/humble/share/slam_toolbox/launch/offline_launch.py || { echo "offline_launch.py runs another node" >&2; exit 1; }
  grep -q "mapper_params_offline.yaml" /opt/ros/humble/share/slam_toolbox/launch/offline_launch.py || { echo "offline_launch.py uses another config" >&2; exit 1; }
  echo "slam_toolbox_offline.sh check: OK"
  exit 0
fi

bag=${1:?bag}; out=${2:?out dir}; name=${3:?name}; rate=${4:-1.0}; build=${5:-/build}
mkdir -p "$out"
export ROS_LOCALHOST_ONLY=1 ROS_HOME=/tmp/ros-home ROS_LOG_DIR="$out/ros-log-$name-slam_toolbox"
cp "$PARAMS" "$out/$name.config.mapper_params_offline.yaml"
node=(ros2 run slam_toolbox sync_slam_toolbox_node --ros-args -r __node:=slam_toolbox --params-file "$PARAMS" -p use_sim_time:=true)
"${node[@]}" > "$out/$name.slam_toolbox.log" 2>&1 &
pid=$!
trap 'kill -INT $pid 2> /dev/null || true' EXIT
# Up once the loop has seen its service. Not a second query after the loop: one ros2 CLI
# discovery can miss a service another just listed (fr-clinic, 2026-11-15: the loop saw it, a
# re-query 4 s later did not, and the run stopped before the bag played).
up=0
for _ in $(seq 1 120); do
  [[ "$(ros2 service list 2> /dev/null)" == *"/slam_toolbox/serialize_map"* ]] && { up=1; break; }
  sleep 1
done
[ "$up" = 1 ] || { echo "slam_toolbox did not come up" >&2; exit 1; }
t0=$(date +%s.%N)
ros2 bag play "$bag" --clock 100 --rate "$rate" > "$out/$name.play.log" 2>&1
t1=$(date +%s.%N)
prev=-1; n=0
for _ in $(seq 1 40); do
  ros2 service call /slam_toolbox/serialize_map slam_toolbox/srv/SerializePoseGraph "{filename: '$out/$name'}" > "$out/$name.serialize.log" 2>&1
  n=$("$build/posegraph_to_tum" "$out/$name.posegraph" "$out/$name.tum" | tail -1 | awk '{print $2}')
  [ "$n" = "$prev" ] && break
  prev=$n
  sleep 15
done
t2=$(date +%s.%N)
# The node process itself (ros2 run's child; SIGINT to the ros2 run wrapper does not reach it).
node_pid() {
  local p
  for p in /proc/[0-9]*; do
    [[ "$(tr '\0' ' ' < "$p/cmdline" 2> /dev/null)" == *lib/slam_toolbox/sync_slam_toolbox_node* ]] && { echo "${p#/proc/}"; return; }
  done
}
np=$(node_pid)
# Its own CPU time (utime + stime of /proc/PID/stat), before it is stopped.
cpu=null
[ -n "$np" ] && cpu=$(awk -v hz="$(getconf CLK_TCK)" '{print ($14 + $15) / hz}' "/proc/$np/stat")
# Stop it: SIGINT, then SIGTERM after 30 s, SIGKILL after 60 s; never an unbounded wait.
for sig in INT TERM KILL; do
  [ -n "$np" ] && kill -s "$sig" "$np" 2> /dev/null || true
  kill -s "$sig" "$pid" 2> /dev/null || true
  for _ in $(seq 1 30); do kill -0 "$pid" 2> /dev/null || break; sleep 1; done
  kill -0 "$pid" 2> /dev/null || break
done
wait "$pid" 2> /dev/null || true
trap - EXIT
warn=$(grep -c -E "Failed to compute odom pose|dropping|Queue size has grown|Failed to create laser" "$out/$name.slam_toolbox.log" || true)
# Scans Karto's Mapper::Process refused because their beam count is not the laser's (the laser
# is made from the first scan; LaserRangeFinder::Validate prints "LaserRangeScan contains N
# range readings, expected M" and the scan is dropped). Only scans past the node's travel and
# time filters reach that check. Counted as logged, unadjusted.
beam_rej=$(grep -c "range readings, expected" "$out/$name.slam_toolbox.log" || true)
printf '{"system": "slam_toolbox", "config": "slam_toolbox config/mapper_params_offline.yaml (unchanged) + use_sim_time true", "node": "%s", "play_rate": %s, "play_wall_s": %s, "drain_wall_s": %s, "node_cpu_s": %s, "scans_in_graph": %s, "warnings": %s, "beam_count_rejections": %s}\n' \
  "${node[*]}" "$rate" "$(awk -v a="$t0" -v b="$t1" 'BEGIN{print b-a}')" "$(awk -v a="$t1" -v b="$t2" 'BEGIN{print b-a}')" "$cpu" "$n" "$warn" "$beam_rej" > "$out/$name.slam_toolbox.json"
echo "$name: slam_toolbox graph holds $n scans; $warn warnings; $beam_rej scans refused for their beam count"
