#!/usr/bin/env bash
# The wing's four sets of E-Call channel maps, one after another in this one process chain,
# never in parallel (tools/radio/fdtd869.py; docs/devices/ECALL.md, "Channel map provenance"):
# interior doors open, then closed, each for the receiver's vertical dipole and then its
# cross-polar part (--source-axis 0.70710678,0.70710678,0 --tag h).
#
#   bash tools/radio/solve_sets.sh --commit SHA [--wing WING] [--out-dir DIR] [--python PY] [--gpu ID]
#                                  [--gpu-wait-max-s S]
#   bash tools/radio/solve_sets.sh --check --commit SHA [...]   dry run: print the commit and the commands
#                                  and, for each record already in DIR, its grid and memory estimate
#
# First the record for each door state (vigil_radio_inputs, into DIR/radio_inputs.{open,closed}.json,
# the file names the data patch commits them under), then the maps into DIR/radio-{open,closed}{,-h},
# every set --device cuda --gpu-gate vram --commit SHA. SHA is the commit of main the sets are
# solved at, given by the caller (no git is asked here; fdtd869.py refuses a short id or +wip).
# DIR defaults to code/target-devices/out; WING to the decided layout's committed fixture,
# fixtures/wing/layout.json, which the records name as their source. This shell puts itself at nice
# 19, and so all it starts. A set that stops (exit 3: no room on the GPU within the bound; 4: a fault
# repeated on a receiver; 5: a stall before any receiver) stops the chain with its code: run the
# script again to resume. The decided layout's grid, measured (fdtd869.py --estimate): 848 x 1412 x
# 152 cells, 16.4 GB (15.2 GiB) per receiver, so each receiver waits for 19.2 GiB free on the GPU.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$ROOT/code/target-devices/out"
PY="$HOME/tools/venvs/vigil-perception/bin/python"   # the CUDA build of torch
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
dry=0
wing="$ROOT/fixtures/wing/layout.json"
gpu=0
wait_s=3600
commit=""
while [ $# -gt 0 ]; do
  case "$1" in
    --check) dry=1 ;;
    --commit) commit="${2:?--commit needs the commit of main the sets are solved at}"; shift ;;
    --wing) wing="${2:?--wing needs a wing file}"; shift ;;
    --out-dir) OUT="${2:?--out-dir needs a directory}"; shift ;;
    --python) PY="${2:?--python needs an interpreter}"; shift ;;
    --gpu) gpu="${2:?--gpu needs an nvidia-smi index or UUID}"; shift ;;
    --gpu-wait-max-s) wait_s="${2:?--gpu-wait-max-s needs seconds}"; shift ;;
    -h|--help) sed -n '2,21p' "$0"; exit 0 ;;
    *) echo "solve_sets: unknown argument $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done
[ -n "$commit" ] || { echo "solve_sets: --commit SHA is required: the commit of main the sets are solved at" >&2; exit 2; }
[ -f "$wing" ] || { echo "solve_sets: no wing file at $wing" >&2; exit 2; }
wing="$(realpath "$wing")"
[ -x "$PY" ] || { echo "solve_sets: no Python at $PY (--python)" >&2; exit 2; }

run() {
  echo "+ $*"
  [ "$dry" = 1 ] || "$@"
}

[ "$dry" = 1 ] || renice -n 19 -p $$ > /dev/null   # this shell only; what it starts inherits it
[ "$dry" = 1 ] || mkdir -p "$OUT"
echo "commit $commit (every set's manifest records it)"
for doors in open closed; do
  run bash -c "cd '$ROOT/code' && '$CARGO' run --release -q -p vigil-ecall --bin vigil_radio_inputs -- --wing '$wing' --interior-doors $doors --out '$OUT/radio_inputs.$doors.json'"
done
for doors in open closed; do
  for pol in vertical cross; do
    if [ "$pol" = cross ]; then
      dir="$OUT/radio-$doors-h"
      extra=(--source-axis 0.70710678,0.70710678,0 --tag h)
    else
      dir="$OUT/radio-$doors"
      extra=()
    fi
    run "$PY" -I "$ROOT/tools/radio/fdtd869.py" --inputs "$OUT/radio_inputs.$doors.json" --out "$dir" \
      --device cuda --gpu-gate vram --gpu "$gpu" --gpu-wait-max-s "$wait_s" --commit "$commit" "${extra[@]}"
  done
done
if [ "$dry" = 1 ]; then
  # What each set will need, from records already made (fdtd869.py --estimate solves nothing;
  # it refuses the commit as each set would).
  for doors in open closed; do
    rec="$OUT/radio_inputs.$doors.json"
    if [ -f "$rec" ]; then
      CUDA_VISIBLE_DEVICES="" "$PY" -I "$ROOT/tools/radio/fdtd869.py" --estimate --inputs "$rec" --commit "$commit"
    else
      echo "($rec is made by the first step; no estimate yet)"
    fi
  done
  echo "check: OK (dry run, 2 records and 4 sets, nothing solved)"
fi
echo "solve_sets: done"
