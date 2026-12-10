#!/usr/bin/env bash
# Software-in-the-loop run of the Vigil nodes on QNX SDP 8.0 x86_64 in a QEMU VM
# (TCG, emulated); no hardware is in the loop.
#
#   code/tools/qnx/hil.sh --check    QNX toolchain and VM tool prerequisites; runs nothing
#   code/tools/qnx/hil.sh --self-test the exit path, with no VM or build: a run that fails in
#                                     the closed loop still writes the manifest's exit line
#   code/tools/qnx/hil.sh            build the nodes for QNX, bake them into a QNX image
#                                     (mkqnximage) that starts them at boot, boot it, run
#                                     the host driver against the gateway, run the same
#                                     driver in-process on Linux, compare; then the
#                                     closed loop (whole world, product on QNX) when
#                                     the perception model exists
#
# The image is the product deployment: /data/vigil holds ceiling-node,
# care-node, robot-node and gateway, and the startup script launches them as
# separate QNX processes (native message passing between them), then prints
# VIGIL-READY. Diagnostics (pidin, hogs, memory) go to the serial console,
# which the host captures; no shell access is needed.
#
# Results (docs/results/qnx/):
#   qnx_run.json, linux_run.json   outputs and timings of both runs
#   compare.json                   one-for-one comparison: same input, same outputs
#   bench.json                     MsgSend→MsgReply round trips on QNX (16 B, 1 kB, 16 kB)
#   console.txt                    the VM console: boot, pidin, hogs, memory
#   closed_loop_{local,qnx}.json   the closed-loop recordings (+ *_perception.json, and
#                                  *_perception_timing.json: each frame's measured inference time)
#   closed_loop_report.json        their comparison
#   inputs.sha256                  the pinned inputs: recording, perception model + its json
#   run_manifest.jsonl             the commit, accelerator, reconnect window and start load,
#                                  then one line per step that completed (a run that stopped
#                                  part way shows which results are missing), and an exit line
#                                  with the status and the load at the end; every line also has
#                                  the scheduling class of this script and of QEMU ("sched")
#   conditions.jsonl               every 10 min of the closed loop: host load average, the
#                                  host's and guest's clocks (TCG on a loaded host slows the guest)
#                                  and the scheduling classes
#   summary.json                   all of it, for the website
set -euo pipefail

CODE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
REPO_DIR="$(cd "$CODE_DIR/.." && pwd)"
VM="$CODE_DIR/tools/qnx/vm.sh"
BUILD="$CODE_DIR/tools/qnx/build.sh"
STATE="${QNX_VM_STATE:-$CODE_DIR/target/qnx-vm}"
OUT="${HIL_OUT:-$REPO_DIR/docs/results/qnx}"
GW_PORT="${QNX_VM_GATEWAY_PORT:-7701}"
# The night the HIL replays: its pinned input, the earlier showcase night
# (fixtures/README.md), gzipped; a plain .json given in HIL_RECORDING is copied as is.
RECORDING="${HIL_RECORDING:-$REPO_DIR/fixtures/recordings/hil/night_bed_exit.json.gz}"
NODES=(ceiling-node care-node robot-node)
SNIPPETS="$STATE/image/local/snippets"
# The room node's perception model (deployed into the image when it exists).
MODEL="${HIL_MODEL:-$REPO_DIR/perception/models/vigilnet_int8.onnx}"
# Simulated seconds of the closed-loop run: 190 s holds both scenes of the episode
# (bed edge, aid fetch and bed exit by 74 s; fall, robot arrival, robot-radar
# breathing check and staff by 185 s). Under TCG the INT8 model takes 15-23 s
# per 5 Hz camera frame on QNX, so this run takes hours.
CLOSED_LOOP_S="${HIL_CLOSED_LOOP_S:-190}"
# How long the host keeps reconnecting for one request before the run fails
# (vigil-nodes bus.rs, VIGIL_GATEWAY_RECONNECT_S; the default there stays
# 1800 s). [D] 4 h for HIL runs. The 18a850c closed loop (2026-11-13) failed
# on one request, not on a wrong output: ceiling Camera seq 8720 got 11
# reconnect attempts over 1802 s, at host load 130, while the guest's 20 s
# diagnostics loop took 18 min between two clock lines. The window bounds how
# long the HIL waits on a starved TCG guest; it is not the product's behaviour.
export VIGIL_GATEWAY_RECONNECT_S="${VIGIL_GATEWAY_RECONNECT_S:-14400}"

fail() { echo "ERROR: $*" >&2; exit 1; }
MANIFEST="$OUT/run_manifest.jsonl"
CONDITIONS="$OUT/conditions.jsonl"
# The conditions a timing was measured under: the host's load average, and the
# host's and the guest's clocks (the guest prints VIGIL-CLOCK every
# diagnostics round). Under TCG on a loaded host the guest's clock falls behind
# the host's; the ratio of their advance between two samples says by how much.
host_load() { cut -d' ' -f1-3 /proc/loadavg | tr ' ' ','; }
# The scheduling class and nice value of process $1 as ps gives them ("TS 19", "IDL -"),
# quoted, or null when there is no such process. A TCG guest's speed is the host CPU its
# QEMU gets: the idle class (SCHED_IDLE) yields to every other job on a loaded host.
sched_of() {
  local s
  s="$(ps -o cls=,ni= -p "$1" 2>/dev/null | awk '{print $1" "$2}')" || true
  if [ -n "$s" ]; then printf '"%s"' "$s"; else printf null; fi
}
# This script's class and, while the VM runs, QEMU's (vm.sh's qemu.pid, if that process is QEMU).
sched() {
  local qemu
  qemu="$(cat "$STATE/qemu.pid" 2>/dev/null || true)"
  if [ -n "$qemu" ]; then
    case "$(ps -o comm= -p "$qemu" 2>/dev/null || true)" in qemu*) ;; *) qemu="" ;; esac
  fi
  printf '"sched":{"hil":%s,"qemu":%s}' "$(sched_of $$)" "$(if [ -n "$qemu" ]; then sched_of "$qemu"; else printf null; fi)"
}
conditions() {
  local guest
  # (stderr first: a run that ends before the VM boots has no serial log yet)
  guest="$(tr -d '\r' 2>/dev/null < "$STATE/serial.log" | grep -a '^VIGIL-CLOCK ' | tail -n 1 | cut -d' ' -f2)"
  printf '"hostEpoch":%s,"hostLoad":[%s],"guestEpoch":%s,%s' "$(date +%s)" "$(host_load)" "${guest:-null}" "$(sched)"
}
# One JSON line per completed step (audit D-03: an interrupted run must say so).
step_done() { printf '{"step":"%s","doneUtc":"%s",%s}\n' "$1" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$(conditions)" >> "$MANIFEST"; }
# The closed loop's sampler of conditions.jsonl: a line now, then one every $1 s. Its pid
# is SAMPLER while it runs.
SAMPLER=""
start_sampler() {
  (while true; do printf '{"utc":"%s",%s}\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$(conditions)" >> "$CONDITIONS"; sleep "$1"; done) &
  SAMPLER=$!
}
# The manifest's last line, however the run ends (a step failed, the closed loop failed, or
# it completed): the exit status and the conditions then, so a run that failed part way
# still records the host load at its end. It also stops the sampler if it runs.
on_exit() {
  local rc=$?
  printf '{"step":"exit","status":%s,"doneUtc":"%s",%s}\n' "$rc" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$(conditions)" >> "$MANIFEST"
  # (after the line: a sampler reaped while the line's own commands run upsets bash's wait)
  if [ -n "$SAMPLER" ]; then kill "$SAMPLER" 2>/dev/null || true; wait "$SAMPLER" 2>/dev/null || true; fi
}
# The only EXIT trap in this script: a second one would replace it (the closed loop's own
# trap did, so a run that failed in the closed loop wrote no exit line). --self-test checks both.
arm_exit() {
  trap on_exit EXIT
}

# A run that fails in the closed loop, with the sampler running, ends its manifest with the
# exit line (status 1) and stops the sampler. In code/target/qnx-hil-self-test.
if [ "${1:-}" = "--self-test" ]; then
  t="$CODE_DIR/target/qnx-hil-self-test"
  mkdir -p "$t"
  : > "$t/run_manifest.jsonl"
  : > "$t/conditions.jsonl"
  echo $$ > "$t/qemu.pid"
  set +e
  (
    set -e
    MANIFEST="$t/run_manifest.jsonl" CONDITIONS="$t/conditions.jsonl" STATE="$t"
    arm_exit
    start_sampler 1
    echo "$SAMPLER" > "$t/sampler.pid"
    # The closed loop fails while the sampler runs (its first line is written).
    for _ in $(seq 50); do if [ -s "$t/conditions.jsonl" ]; then break; fi; sleep 0.1; done
    false   # stands for the closed loop failing: vigil_hil closed-loop exits non-zero
    echo "self-test: the run went on after the closed loop failed" >&2
  )
  rc=$?
  set -e
  [ "$rc" = 1 ] || fail "self-test: the failing run exited $rc, not 1"
  tail -n 1 "$t/run_manifest.jsonl" | grep -q '^{"step":"exit","status":1,"doneUtc":"' \
    || fail "self-test: no exit line after a failing closed loop: $(tail -n 1 "$t/run_manifest.jsonl")"
  [ -s "$t/conditions.jsonl" ] || fail "self-test: the sampler wrote no conditions line"
  # The conditions name this script's scheduling class, and QEMU's only for a QEMU process: the
  # state dir's qemu.pid names this shell, so QEMU's is null.
  want="\"sched\":{\"hil\":$(sched_of $$),\"qemu\":null}"
  head -n 1 "$t/conditions.jsonl" | grep -qF "$want" || fail "self-test: no $want in $(head -n 1 "$t/conditions.jsonl")"
  tail -n 1 "$t/run_manifest.jsonl" | grep -qF "$want" || fail "self-test: no $want in the exit line"
  for _ in $(seq 50); do kill -0 "$(cat "$t/sampler.pid")" 2>/dev/null || break; sleep 0.1; done
  ! kill -0 "$(cat "$t/sampler.pid")" 2>/dev/null || fail "self-test: the sampler still runs 5 s after the exit"
  [ "$(grep -cE '^[[:space:]]*trap ' "$0")" = 1 ] || fail "self-test: hil.sh must set exactly one trap, in arm_exit"
  # A state dir too long for QEMU's sockets fails --check (port 1 for both
  # forwards: vm.sh's busy-port probe then connects to no one's VM), and a
  # run tests it before the first build.
  rc=0; out=$(QNX_VM_STATE="/$(printf 'a%.0s' $(seq 100))" QNX_VM_SSH_PORT=1 QNX_VM_GATEWAY_PORT=1 "$0" --check 2>&1) || rc=$?
  [ "$rc" != 0 ] && grep -q 'TOO LONG' <<<"$out" || fail "self-test: --check passed a state dir too long for QEMU's sockets: $out"
  # (No match is an empty line number, reported below: not a silent exit under pipefail.)
  paths_at=$(grep -nE '^"\$VM" --check-paths \|\|' "$0" | head -n 1 | cut -d: -f1 || true)
  build_at=$(grep -nE '^"\$BUILD" ' "$0" | head -n 1 | cut -d: -f1 || true)
  [ -n "$paths_at" ] && [ -n "$build_at" ] && [ "$paths_at" -lt "$build_at" ] \
    || fail "self-test: a run must test the socket paths (line ${paths_at:-none}) before its first build (line ${build_at:-none})"
  echo "self-test: OK"
  exit 0
fi

if [ "${1:-}" = "--check" ]; then
  # First: a state dir too long for QEMU's sockets fails here, not after a build.
  "$VM" --check-paths
  "$BUILD" --check
  "$VM" --check || true
  [ -f "$RECORDING" ] || fail "missing $RECORDING"
  echo "check: OK"
  exit 0
fi

# QEMU's sockets live in the state dir: a path too long for them fails here,
# before the first build, not at boot after it (vm.sh --check-paths).
"$VM" --check-paths || fail "QNX_VM_STATE=$STATE is too long for QEMU's Unix sockets"

mkdir -p "$OUT" "$SNIPPETS"
# The first line: what ran and under which conditions (the accelerator vm.sh
# boots with, the reconnect window above, the host load and this script's
# scheduling class at the start; the guest clock and QEMU's class come later,
# this run's VM has not booted yet).
printf '{"commit":"%s","dirty":%s,"startedUtc":"%s","closedLoopS":%s,"accel":"%s","reconnectWindowS":%s,"hostLoad":[%s],%s}\n' \
  "$(git -C "$REPO_DIR" rev-parse HEAD)" \
  "$(git -C "$REPO_DIR" status --porcelain -- code | grep -q . && echo true || echo false)" \
  "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$CLOSED_LOOP_S" "$("$VM" --accel)" "$VIGIL_GATEWAY_RECONNECT_S" \
  "$(host_load)" "$(sched)" > "$MANIFEST"
# The last line, however the run ends (on_exit).
arm_exit
# Pin the inputs: other jobs may rewrite the recording or the model during a run
# that takes hours, so every stage reads these copies, and their checksums go
# with the results.
INPUTS="$STATE/inputs"
mkdir -p "$INPUTS"
[ -f "$RECORDING" ] || fail "missing $RECORDING"
case "$RECORDING" in
  *.gz) gzip -dc "$RECORDING" > "$INPUTS/recording.json" || fail "cannot inflate $RECORDING" ;;
  *) cp "$RECORDING" "$INPUTS/recording.json" ;;
esac
RECORDING="$INPUTS/recording.json"
if [ -f "$MODEL" ]; then
  cp "$MODEL" "$INPUTS/vigilnet_int8.onnx"
  cp "${MODEL%.onnx}.json" "$INPUTS/vigilnet_int8.json"
  MODEL="$INPUTS/vigilnet_int8.onnx"
fi
(cd "$INPUTS" && sha256sum recording.json $([ -f vigilnet_int8.onnx ] && echo vigilnet_int8.onnx vigilnet_int8.json)) > "$OUT/inputs.sha256"
echo "== inputs pinned in $INPUTS"; cat "$OUT/inputs.sha256"
echo "== build the nodes for QNX (x86_64-pc-qnx)"
"$BUILD" -p vigil-nodes >/dev/null
bin="$("$BUILD" --print-out)"

# The gateway link is Noise IK (docs/devices/SECURITY.md): the gateway in the image
# has its own static key; the host driver pins its public key and is the only host
# key on the gateway's allow-list. Keys are made once per state directory, like a
# commissioned site, and reused by later runs. --hil-feed lets the host push frames
# into the room-node feed (HostReq::Feed); a gateway without it refuses them.
echo "== gateway link keys"
KEYS="$STATE/keys"
mkdir -p "$KEYS"
# DEP-02: the gateway built as the device's is, without the simulator's sim-checkpoint feature.
python3 "$REPO_DIR/tools/provenance/feature_firewall.py" --cargo "$HOME/.cargo/bin/cargo" --manifest "$CODE_DIR/Cargo.toml" -p vigil-nodes \
  || fail "the gateway build would resolve sim-checkpoint (DEP-02)"
(cd "$CODE_DIR" && "$HOME/.cargo/bin/cargo" build --release -q -p vigil-nodes --bin gateway)
HOST_GATEWAY="$CODE_DIR/target/release/gateway"
[ -f "$KEYS/gateway.key" ] || "$HOST_GATEWAY" --gen-key "$KEYS/gateway.key" > "$KEYS/gateway.pub"
[ -f "$KEYS/host.key" ] || "$HOST_GATEWAY" --gen-key "$KEYS/host.key" > "$KEYS/host.pub"
cp "$KEYS/host.pub" "$KEYS/allow"
export VIGIL_GATEWAY_KEYS="$KEYS"

echo "== image contents: /data/vigil and the startup commands"
{
  echo "# Vigil node processes (written by code/tools/qnx/hil.sh)"
  echo "[type=dir uid=0 gid=0 dperms=0755] vigil"
  for b in "${NODES[@]}" gateway; do
    echo "[uid=0 gid=0 perms=0755] vigil/$b=$bin/$b"
  done
  echo "[uid=0 gid=0 perms=0600] vigil/gateway.key=$KEYS/gateway.key"
  echo "[uid=0 gid=0 perms=0644] vigil/allow=$KEYS/allow"
  if [ -f "$MODEL" ]; then
    echo "[uid=0 gid=0 perms=0644] vigil/vigilnet_int8.onnx=$MODEL"
    echo "[uid=0 gid=0 perms=0644] vigil/vigilnet_int8.json=${MODEL%.onnx}.json"
  fi
} > "$SNIPPETS/data_files.custom"
cat > "$SNIPPETS/post_start.custom" <<EOF
# Vigil: the product's node processes over QNX native message passing (written by code/tools/qnx/hil.sh)
echo "---> Starting Vigil nodes"
cd /data/vigil
# Each service detached into its own session (on -d), so the end of the startup
# script does not take it down.
for n in ${NODES[*]}; do on -d ./\$n > /dev/ser1 2>&1; done
sleep 1
on -d ./gateway --listen 0.0.0.0:$GW_PORT --key ./gateway.key --allow ./allow --hil-feed > /dev/ser1 2>&1
sleep 1
echo "VIGIL-PIDIN-BEGIN"; pidin -f anbtp | grep -E "PID|node|gateway"; echo "VIGIL-PIDIN-END"
echo "VIGIL-READY \$(uname -a)"
on -d ksh -c 'while true; do
    sleep 20
    echo "VIGIL-CLOCK \$(date +%s)"
    echo "VIGIL-HOGS-BEGIN"; hogs -i 1 -s 5 2>&1; echo "VIGIL-HOGS-END"
    echo "VIGIL-MEM-BEGIN"; for n in ${NODES[*]} gateway; do pidin -p \$n mem 2>&1; done; echo "VIGIL-MEM-END"
  done > /dev/ser1 2>&1'
EOF

echo "== build and boot the image"
"$VM" --stop >/dev/null
"$VM" --build-image >/dev/null
"$VM" --reset-disk >/dev/null
"$VM" --start

echo "== build the host driver"
(cd "$CODE_DIR" && "$HOME/.cargo/bin/cargo" build --release -q -p vigil-hil)
HIL="$CODE_DIR/target/release/vigil_hil"

echo "== QNX run (host driver → TCP → gateway → MsgSend → node processes)"
(cd "$CODE_DIR" && "$HIL" run --bus "tcp:127.0.0.1:$GW_PORT" --recording "$RECORDING" --out "$OUT/qnx_run.json")
step_done qnx-run
echo "== message-passing benchmark on QNX"
(cd "$CODE_DIR" && "$HIL" bench --bus "tcp:127.0.0.1:$GW_PORT" --out "$OUT/bench.json")
step_done bench
sleep 30 # one more diagnostics round on the console
tr -d '\r' < "$STATE/serial.log" > "$OUT/console.txt"

echo "== the same driver, in-process on Linux"
(cd "$CODE_DIR" && "$HIL" run --bus local --recording "$RECORDING" --out "$OUT/linux_run.json")
step_done linux-run

echo "== compare"
(cd "$CODE_DIR" && "$HIL" compare "$OUT/linux_run.json" "$OUT/qnx_run.json" --out "$OUT/compare.json" --check)
step_done compare

if [ -f "$MODEL" ]; then
  echo "== closed loop (${CLOSED_LOOP_S} s): the whole world, product in-process, then on QNX"
  # The closed loop takes hours: sample the conditions every 10 min meanwhile.
  : > "$CONDITIONS"
  # (on_exit stops it if the closed loop fails)
  start_sampler 600
  (cd "$CODE_DIR" && "$HIL" closed-loop --bus "tcp:127.0.0.1:$GW_PORT" --duration "$CLOSED_LOOP_S" \
    --model "$MODEL" --model-on-node /data/vigil/vigilnet_int8.onnx --out-dir "$OUT" --check)
  kill "$SAMPLER" 2>/dev/null || true
  SAMPLER=""
  step_done closed-loop
  tr -d '\r' < "$STATE/serial.log" > "$OUT/console.txt"
else
  echo "== closed loop skipped: no perception model at $MODEL"
fi

echo "== summary (summary.json for the website, the timing table for docs/QNX.md)"
(cd "$CODE_DIR" && "$HIL" summary --dir "$OUT")
step_done summary
