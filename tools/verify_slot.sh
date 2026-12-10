#!/usr/bin/env bash
# Verify slots (#258): a fixed set of scratch slots for tools/verify_patch.sh, so a verify needs no
# export of HEAD and the disk the verifies use never grows. Also the start-gated launcher (formerly
# code/target-landing/tools/gated_run.sh, untracked), with its self-test.
#
#   bash ROOT/code/target-scratch/bin/verify_slot.sh run NAME OUTDIR [--slot K] -- [verify_patch args] PATCH...
#   bash ROOT/code/target-scratch/bin/verify_slot.sh gated NAME OUTDIR -- CMD [ARGS...]    the start gate and the launch, no slot
#   tools/verify_slot.sh status                     each slot: free, busy or broken, its HEAD; whether bin/ is HEAD's
#   tools/verify_slot.sh --check                    self-test of a checkout's copy (a stub verify, no builds);
#                                                   hermetic (#270): the caller's EXPECT_HEAD, GATED_*, VERIFY_SLOT*,
#                                                   VERIFY_PATCH_*, VIGIL_*, CARGO_BUILD_JOBS and STUB_* are cleared first
#
# The launcher never runs from a slot, nor from any checkout a run may rewrite (finding 11): run and
# gated first make <scratch root>/bin/ HEAD's, then re-execute bin/'s copy. Under a flock on
# <scratch root>/.bin.lock (the first install and every refresh, so launchers at once never race):
# when bin/ is not ROOT's HEAD:tools/verify_slot.sh and HEAD:tools/scratch.py byte for byte, the two
# are written anew (git's blobs, mode 444) into <scratch root>/.bin.new.PID, which swaps places with
# bin/ at once (scratch.py exchange: renameat2 RENAME_EXCHANGE; the first time with an empty bin/),
# and the old copy, now .bin.new.PID, is removed: a launcher still running it keeps reading its open
# file, and no bin file is ever written in place. bin/'s copy opens its scratch.py once (fd 5) while
# that lock is still held, so a launcher's verify_slot.sh and scratch.py are always one HEAD's,
# however often bin/ is refreshed after; a launcher already running from a bin/ that is HEAD's
# neither refreshes nor re-executes (VERIFY_SLOT_REEXEC: the copy re-executed goes on, no loop). The
# first time, run any HEAD checkout's tools/verify_slot.sh: it installs bin/ and re-executes there.
#
# A slot is ROOT/code/target-scratch/verify/slot-K/ (K = 1..VERIFY_SLOTS, default 3), a permanent
# lease of tools/scratch.py (owner verify): slot-K/lock (flock, held by the launcher), slot-K/run.lock
# (flock, held for the verify's whole life by the flock(1) process the verify runs under, so a verify
# whose launcher was killed keeps its slot), slot-K/head (a detached worktree of ROOT: HEAD's tools,
# which judge) and slot-K/vp (its VERIFY_PATCH_DIR: the patched tree, cargo's build dir, HEAD's gate
# baseline and head-steps, the node_modules view). One tree per build dir; nothing in a slot is per
# run once the run has handed off.
#
# run, in order:
#  1. OUTDIR/NAME.verify.log, NAME.pid and NAME.run.txt made at once with noclobber: a NAME used
#     before, or by a run going on, is refused (exit 2) before anything else; NAME.run.txt gets the
#     sha256 of this verify_slot.sh as it was at the start. The verify (or CMD) gets
#     VIGIL_OPTICS_SKIP_GPU_TESTS=1 (vigil-optics' GPU tests skipped; =0 runs them) and
#     CARGO_BUILD_JOBS=4 unless the caller set them; NAME.run.txt gets both values ("env ...",
#     each "(default)" or "(the caller's)");
#  2. a slot: --slot K, else the first free one (every 15 s until one is). Free: slot-K/lock,
#     slot-K/run.lock and slot-K/vp/lock (verify_patch's own) all unheld, and no process
#     slot-K/run.env names alive (the launcher that wrote it, and the verify, which writes its own pid
#     there before it takes run.lock, while it still holds the slot lock: pid and start time, so a pid
#     used again is not taken for it). A slot's lease missing is made again (its record, or its
#     folder); a retired one (released with --retire-slot) is not used; a run its launcher left
#     (SIGKILL: slot-K/run.env) is handed off first, into its own OUTDIR;
#  3. the start gate, every 15 s until it passes: free disk on ROOT's filesystem >= GATED_DISK_FLOOR
#     MiB (512000), and the mean count of runnable non-idle-class threads (ps -eLo cls=,stat=) over
#     GATED_SAMPLES samples GATED_INTERVAL s apart (12 x 5 s) below GATED_MEAN_BELOW (10); every
#     sample in OUTDIR/NAME.gate.log;
#  4. tools/scratch.py gc, at nice 19 and idle IO, at most VERIFY_SLOT_GC_SECONDS (600) s (it stops at
#     a record boundary; a signal to the launcher stops it at the next one): OUTDIR/NAME.gc.log;
#  5. EXPECT_HEAD, when set, must be ROOT's HEAD, or nothing runs (exit 3, "HEAD moved");
#  6. the slot made ready at that HEAD: a stale index.lock of slot-K/head or slot-K/vp/tree removed
#     when nothing uses the slot (scratch.py in-use); a slot marked broken rebuilt (its two trees made
#     anew, vp's build, caches and baselines kept: slot-K/head is never removed first, a new worktree
#     slot-K/head.new swaps places with it at once (scratch.py exchange), git worktree repair fixes
#     both registrations, then the old tree is removed); slot-K/head refreshed as verify_patch refreshes its
#     tree (reset --hard, clean -fdx but web/node_modules, checkout --detach, reset --hard),
#     web/node_modules linked to ROOT's. A slot that cannot be made ready is marked broken in its
#     record and the next slot is tried (a run never dies on one slot while another can be used);
#  7. slot-K/head/tools/verify_patch.sh (HEAD's) with VERIFY_PATCH_DIR=slot-K/vp, in a session of its
#     own, under flock -o slot-K/run.lock, at nice 19 and idle class, stdin /dev/null, stdout and
#     stderr to OUTDIR/NAME.verify.log, none of the launcher's fds (the slot lock, bin/'s lock and
#     scratch.py) given; the launcher's PID in OUTDIR/NAME.pid. SIGTERM, SIGINT or SIGHUP to the
#     launcher go to the whole verify. A run's launcher, and its verify, work in OUTDIR (its paths
#     made absolute first), so a caller's directory inside a slot never makes the launcher a user of it;
#  8. the hand-off, into OUTDIR (durable): NAME.scratch/ (the run's logs dir with every step and cargo
#     test log, its gate and gate-steps runs, HEAD's gate baseline and head-steps: the layout
#     tools/landing/expected_failures.py reads), NAME.expected_failures.txt (the patched tree's),
#     NAME.verify.rescore.log (NAME.verify.log with the slot's VERIFY_PATCH_DIR replaced by
#     NAME.scratch in its step lines' log paths, so the scorer finds each log it names; every other
#     line as printed, so a gate line naming a path in the slot is the step log's to the byte (#273:
#     the scorer's check for another run's log compares them) and NAME.run.txt (slot, ROOT, HEAD, the
#     tools' and patches' sha256, the re-score command, also printed), and the patches, frozen (mode
#     444): NAME.patch for one, NAME.1.patch, NAME.2.patch ... in the order given for more, each one's
#     sha256 in NAME.run.txt ("patch SHA256 PATH -> COPY") unless that line is there already. The
#     slot's per-run dirs are emptied once copied (their folders made writable first, never through a
#     symlink: find -P, a symlink itself only unlinked); one that cannot be removed is moved to
#     slot-K/vp/.stale (never handed to a later run), one left from before is handed off as
#     NAME.leftover.scratch; baselines of other HEADs dropped; the build and caches stay; then the
#     slot's tree is made clean (git reset --hard, git clean -fd: the patch undone, the ignored build
#     files kept), so a slot is clean between runs and a retired one can be gc'd. While a run may still
#     be live in the slot (its run.lock held, or a process its run.env names alive, this launcher
#     aside), the hand-off, the sweep of left per-run dirs and the drop of old caches leave the slot
#     as it is (finding 13);
#  9. "NAME exit RC HH:MM:SS head=SHA" in NAME.gate.log, SHA the HEAD it verified (when ROOT's HEAD
#     moved meanwhile: "root-head=NEW (HEAD moved during the run)"; stopped before the launch:
#     "head=none"); the slot is free when the launcher exits; its exit status is the verify's
#     (2: usage or no usable slot, 3: HEAD moved).
# gated: steps 1, 3, 5 and 7 (without a slot or run.lock) for any CMD, and the status line.
#
# ROOT: $VIGIL_ROOT, else this file's checkout cut at its first /code/target- (so bin/'s copy,
# ROOT/code/target-scratch/bin/verify_slot.sh, or HEAD's copy in any HEAD export under code/target-*,
# finds ROOT); refused unless `git -C ROOT rev-parse --show-toplevel` is ROOT. The scratch root:
# $VIGIL_SCRATCH_ROOT, else ROOT/code/target-scratch. bin/'s copy, re-executed, is given both (and
# where ROOT came from). Both are printed first in every run's gate log, then the launcher, what it
# was started as and what was done to bin/. TMPDIR must be at most 45 bytes (verify_patch's
# tmpdir_guard), checked before anything waits.

set -uo pipefail

# --check is hermetic (#270): each variable that steers a launcher (EXPECT_HEAD, its start gate's
# GATED_*, VERIFY_SLOTS and VERIFY_SLOT_*, VIGIL_ROOT, which tools/scratch.py also takes over its
# --repo, and VIGIL_SCRATCH_ROOT), a verify (VERIFY_PATCH_DIR, and the two the launcher defaults:
# VIGIL_OPTICS_SKIP_GPU_TESTS, CARGO_BUILD_JOBS) or the stub verify (STUB_*), as the caller's
# environment has it, is cleared before anything here reads it: no run of the self-test sees it (a
# gate run under `verify_slot.sh gated` passes its EXPECT_HEAD on). TMPDIR stays (its fixtures'
# place); the test's own stops come as arguments (--stop, --parent), never from the environment.
if [ "${1:-}" = --check ]; then
  for _v in $(compgen -v); do
    case "$_v" in EXPECT_HEAD|GATED_*|VERIFY_SLOT*|VERIFY_PATCH_*|VIGIL_*|CARGO_BUILD_JOBS|STUB_*) unset -v "$_v" ;; esac
  done
  unset -v _v
fi

HERE="$(cd "$(dirname "$0")" && pwd -P)"
SELF="$HERE/$(basename "$0")"
SELF_SHA="$(sha256sum < "$SELF" | cut -d' ' -f1)"   # at the start (for bin/'s copy, still under .bin.lock)
SCRATCH_PY="$HERE/scratch.py"   # bin/'s copy: /dev/fd/5, the scratch.py it opened with itself (use_bin)
# Given by from_bin to the copy it re-executes, and not passed on to anything this runs.
REEXEC="${VERIFY_SLOT_REEXEC:-}"; R_ROOT="${VERIFY_SLOT_ROOT:-}"; R_SCR="${VERIFY_SLOT_SCR:-}"
R_FROM="${VERIFY_SLOT_ROOT_FROM:-}"; BIN_NOTE="${VERIFY_SLOT_BIN_NOTE:-}"; STARTED_AS="${VERIFY_SLOT_STARTED_AS:-}"
unset VERIFY_SLOT_REEXEC VERIFY_SLOT_ROOT VERIFY_SLOT_SCR VERIFY_SLOT_ROOT_FROM VERIFY_SLOT_BIN_NOTE VERIFY_SLOT_STARTED_AS
TMPDIR_MAX=45   # tools/verify_patch.sh's TMPDIR_MAX (the self-test holds them equal)
NSLOTS="${VERIFY_SLOTS:-3}"
GATED_SAMPLES=${GATED_SAMPLES:-12}
GATED_INTERVAL=${GATED_INTERVAL:-5}
GATED_DISK_FLOOR=${GATED_DISK_FLOOR:-512000}
GATED_MEAN_BELOW=${GATED_MEAN_BELOW:-10}
GC_SECONDS=${VERIFY_SLOT_GC_SECONDS:-600}

die() { echo "verify_slot: $*" >&2; exit 2; }
say() { echo "$*"; [ -z "${G:-}" ] || echo "$*" >> "$G"; }

# ROOT from a tools/ directory's checkout: cut at the first /code/target-, else the checkout.
root_from() { local p="$1"; echo "${p%%/code/target-*}"; }
choose_root() {
  if [ -n "$REEXEC" ]; then ROOT="$R_ROOT"; ROOT_SOURCE="$R_FROM"
  elif [ -n "${VIGIL_ROOT:-}" ]; then ROOT="$VIGIL_ROOT"; ROOT_SOURCE=VIGIL_ROOT
  else ROOT="$(root_from "$(cd "$HERE/.." && pwd -P)")"; ROOT_SOURCE="this file's path, $HERE/verify_slot.sh"; fi
  ROOT="$(realpath -m "$ROOT")"
  local top; top="$(git -C "$ROOT" rev-parse --show-toplevel 2>/dev/null || true)"
  [ -n "$top" ] && [ "$(realpath -m "$top")" = "$ROOT" ] \
    || die "ROOT $ROOT (from $ROOT_SOURCE) is not a git checkout's top folder (git rev-parse --show-toplevel: ${top:-nothing})"
  if [ -n "$REEXEC" ]; then SCR="$R_SCR"; else SCR="$(realpath -m "${VIGIL_SCRATCH_ROOT:-$ROOT/code/target-scratch}")"; fi
}
scratch() { python3 -I "$SCRATCH_PY" --root "$SCR" --repo "$ROOT" "$@"; }
# scratch.py for a slot: its stderr into OUTDIR/NAME.slot.log, and what it says beyond the ROOT line
# into the gate log too (a slot's lease made again, say); stdout as it is.
sq() {
  local tmp="$OUT/$NAME.slot.log.tmp" r
  scratch "$@" 2> "$tmp"; r=$?
  cat "$tmp" >> "$OUT/$NAME.slot.log"
  grep -v '^scratch: ROOT ' "$tmp" | while IFS= read -r l; do echo "$l" >> "$G"; echo "$l" >&2; done
  rm -f -- "$tmp"
  return "$r"
}

tmpdir_guard() {
  local d="${TMPDIR:-/tmp}" n
  n=$(printf '%s' "$d" | wc -c)
  [ "$n" -le "$TMPDIR_MAX" ] || die "TMPDIR is $n bytes ($d), over the ${TMPDIR_MAX}-byte limit of tools/verify_patch.sh's tmpdir_guard"
}

# Every folder under $1 made writable, so that it can be removed, never through a symlink (N4): $1 a
# symlink is left as it is (only the link is removed after), and find -P follows none inside.
writable() { [ -L "$1" ] || [ ! -d "$1" ] || find -P "$1" -type d ! -perm -u+w -exec chmod u+w {} + 2> /dev/null; }

# A process's state and start time (/proc/PID/stat fields 3 and 22); nothing when there is none.
pinfo() { local s; { read -r s < "/proc/$1/stat"; } 2> /dev/null || return 0; s=${s##*) }; set -- $s; echo "$1 ${20}"; }
pstart() { local s; s=$(pinfo "$1"); echo "${s#* }"; }
# PID ($1) is the process that started at START ($2) and not a zombie: a pid used again is not it.
alive() { local s; [ -n "${1:-}" ] && [ -n "${2:-}" ] || return 1; s=$(pinfo "$1"); [ -n "$s" ] && [ "${s#* }" = "$2" ] && [ "${s%% *}" != Z ]; }

# ---- bin/: where every launcher runs (finding 11) ------------------------------------------------
BIN_FILES=(verify_slot.sh scratch.py)
# bin/ is HEAD $1's: a folder (no symlink) holding HEAD:tools/F byte for byte for each of BIN_FILES.
bin_current() { # SHA
  local f
  [ -n "$1" ] && [ -d "$SCR/bin" ] && [ ! -L "$SCR/bin" ] || return 1
  for f in "${BIN_FILES[@]}"; do
    [ -f "$SCR/bin/$f" ] && [ ! -L "$SCR/bin/$f" ] || return 1
    git -C "$ROOT" cat-file blob "$1:tools/$f" 2> /dev/null | cmp -s - "$SCR/bin/$f" || return 1
  done
}
# bin/ made HEAD $1's (under .bin.lock): written anew next to it, the two swapped at once, the old
# copy removed. Never a file of bin/ written in place.
bin_refresh() { # SHA
  local sha="$1" new="$SCR/.bin.new.$$" f e err
  for e in "$SCR"/.bin.new.*; do   # a launcher killed mid-refresh left it (every refresh holds the lock)
    [ -e "$e" ] || [ -L "$e" ] || continue
    writable "$e"; rm -rf --one-file-system -- "$e" || return 1
  done
  mkdir -- "$new" || return 1
  for f in "${BIN_FILES[@]}"; do
    git -C "$ROOT" cat-file blob "$sha:tools/$f" > "$new/$f" && chmod 444 -- "$new/$f" || { echo "verify_slot: no tools/$f at HEAD $sha" >&2; return 1; }
  done
  if [ ! -e "$SCR/bin" ] && [ ! -L "$SCR/bin" ]; then mkdir -- "$SCR/bin" || return 1; fi   # the first install: an empty bin/ to swap with
  err=$(python3 -I "$new/scratch.py" --root "$SCR" --repo "$ROOT" exchange "$new" "$SCR/bin" 2>&1 > /dev/null) || { printf '%s\n' "$err" >&2; return 1; }
  rm -rf --one-file-system -- "$new"   # the old copy (the first time, the empty bin/); a launcher running it keeps its open file
}
# run and gated: bin/ made HEAD's, then this goes on as bin/'s copy (exec, the same arguments): this
# returns only in bin/'s copy, which is current. BIN_NOTE: what was done to bin/.
from_bin() { # CMD ARGS...
  local bin="$SCR/bin" sha w
  if [ -n "$REEXEC" ]; then   # the copy from_bin re-executed: it goes on, it never refreshes again
    [ "$REEXEC" = "$SELF" ] && [ "$SELF" = "$bin/verify_slot.sh" ] || die "re-executed as $SELF, not as $REEXEC ($bin/verify_slot.sh): not run"
    use_bin; return 0
  fi
  { mkdir -p -- "$SCR" && exec 6>> "$SCR/.bin.lock" && flock 6; } || die "could not take $SCR/.bin.lock"
  sha=$(git -C "$ROOT" rev-parse --verify -q HEAD) || die "ROOT $ROOT has no HEAD"
  if bin_current "$sha"; then
    BIN_NOTE="bin/ already HEAD $sha's"
    if [ "$SELF" = "$bin/verify_slot.sh" ]; then use_bin; return 0; fi   # bin/'s copy, current: no refresh, no exec
  else
    if [ -e "$bin" ] || [ -L "$bin" ]; then w=refreshed; else w=installed; fi
    bin_refresh "$sha" || die "could not make $bin HEAD $sha's (above): not run"
    BIN_NOTE="bin/ $w from HEAD $sha"
  fi
  # .bin.lock (fd 6) stays held across the exec, until bin/'s copy has opened its scratch.py.
  exec env VERIFY_SLOT_REEXEC="$bin/verify_slot.sh" VERIFY_SLOT_ROOT="$ROOT" VERIFY_SLOT_SCR="$SCR" VERIFY_SLOT_ROOT_FROM="$ROOT_SOURCE" \
    VERIFY_SLOT_BIN_NOTE="$BIN_NOTE" VERIFY_SLOT_STARTED_AS="$SELF" bash "$bin/verify_slot.sh" "$@"
}
# bin/'s copy: its scratch.py opened once (fd 5) while .bin.lock (fd 6) is held, then the lock let go.
use_bin() {
  exec 5< "$HERE/scratch.py" || die "could not open $HERE/scratch.py"
  exec 6>&-
  SCRATCH_PY=/dev/fd/5
}

# ---- signals, the start gate (gated_run's), the launch ---------------------------------------------
got=""
child=""
on_signal() { got="$1"; [ -z "$child" ] || kill -s "$1" -- "-$child" 2>/dev/null || kill -s "$1" "$child" 2>/dev/null || true; }
nap() { sleep "$1" & wait $! 2>/dev/null; }   # a wait a trapped signal ends at once
# Wait for $child through signals (forwarded by on_signal); RC its exit status.
bgwait() {
  local r r2
  while :; do
    wait "$child"; r=$?
    if ! kill -0 "$child" 2>/dev/null; then
      wait "$child" 2>/dev/null; r2=$?   # a signal that ended the wait as it exited: its own status
      [ "$r2" = 127 ] || r=$r2
      RC=$r; break
    fi
    nap 1   # wait came back with it alive: a signal (forwarded), or it is stopped
  done
  child=""
}
disk_mib() { df --output=avail -BM "$ROOT" | tail -1 | tr -dc 0-9; }
loadavg() { cut -d' ' -f1-3 /proc/loadavg | tr ' ' /; }
runnable() { ps -eLo cls=,stat= | awk '$1!="IDL" && $2 ~ /^R/' | wc -l; }
gate() { # $1 = gate log, $2 = name
  local m d i sum
  while :; do
    d=$(disk_mib)
    sum=0
    for ((i = 0; i < GATED_SAMPLES; i++)); do sum=$((sum + $(runnable))); nap "$GATED_INTERVAL"; [ -z "$got" ] || return 1; done
    m=$(awk -v s="$sum" -v n="$GATED_SAMPLES" 'BEGIN {printf "%.2f", s/n}')
    echo "$(date +%T) $2 mean=$m loadavg=$(loadavg) disk=${d}M" >> "$1"
    if [ "$d" -ge "$GATED_DISK_FLOOR" ] && awk -v m="$m" -v b="$GATED_MEAN_BELOW" 'BEGIN{exit !(m<b)}'; then
      echo "gate pass $2 $(date +%T)" >> "$1"
      return 0
    fi
    nap 15
    [ -z "$got" ] || return 1
  done
}

# Step 1: the run's OUTDIR files. One run per NAME: its verify log, pid file and run record are made
# with noclobber (O_EXCL), so a second run of the NAME is refused at once, even while the first runs.
prepare_out() { # NAME OUTDIR
  [[ "$1" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || die "NAME $1: letters, digits, ., - and _"
  [ -d "$2" ] || die "no OUTDIR $2"
  NAME="$1"; OUT="$(cd "$2" && pwd -P)"
  LOGF="$OUT/$NAME.verify.log"; PIDF="$OUT/$NAME.pid"; RUNF="$OUT/$NAME.run.txt"
  local f
  for f in "$LOGF" "$PIDF" "$RUNF"; do
    ( set -C; : > "$f" ) 2> /dev/null || die "$f exists: NAME $NAME was used before (or is running): refused"
  done
  G="$OUT/$NAME.gate.log"
  say "verify_slot: ROOT $ROOT (from $ROOT_SOURCE); scratch root $SCR"
  [ -z "$BIN_NOTE" ] || say "verify_slot: launcher $SELF${STARTED_AS:+ (started as $STARTED_AS)}: $BIN_NOTE"
  { echo "name $NAME"; echo "ROOT $ROOT (from $ROOT_SOURCE)"; echo "verify_slot.sh $SELF_SHA ($SELF, at the start)"
    echo "scratch.py $(sha256sum < "$SCRATCH_PY" | cut -d' ' -f1) ($([ "$SCRATCH_PY" = /dev/fd/5 ] && echo "$HERE/scratch.py, opened with the launcher" || echo "$SCRATCH_PY"))"; } >> "$RUNF"
  # The verify's (or CMD's) defaults, so no launch line can forget them: vigil-optics' GPU tests
  # skipped (the GPU is not Vigil's) and 4 cargo build jobs, unless the caller set them (a caller
  # who wants the GPU sets VIGIL_OPTICS_SKIP_GPU_TESTS=0); both values in NAME.run.txt.
  local gpu="the caller's" jobs="the caller's"
  [ -n "${VIGIL_OPTICS_SKIP_GPU_TESTS:-}" ] || { VIGIL_OPTICS_SKIP_GPU_TESTS=1; gpu=default; }
  [ -n "${CARGO_BUILD_JOBS:-}" ] || { CARGO_BUILD_JOBS=4; jobs=default; }
  export VIGIL_OPTICS_SKIP_GPU_TESTS CARGO_BUILD_JOBS
  echo "env VIGIL_OPTICS_SKIP_GPU_TESTS=$VIGIL_OPTICS_SKIP_GPU_TESTS ($gpu) CARGO_BUILD_JOBS=$CARGO_BUILD_JOBS ($jobs)" >> "$RUNF"
}

# Step 7: CMD in a session of its own, nice 19, idle class, under flock -o LOCK (- for none: gated);
# the launcher's fds 5 (scratch.py), 6 (.bin.lock), 7 and 8 (the slot lock) not given. Under a lock,
# the verify writes its own pid and start time to slot-K/run.env first, then becomes flock(1): until
# then it still holds the slot lock (fd 8, the launcher's), so no other run can take the slot while
# a verify that may still take run.lock is not named there. Waits through signals; RC its exit status.
launch() { # HEAD-SHA LAUNCH-SUFFIX LOCK -- CMD...
  local sha="$1" extra="$2" lock="$3"; shift 4
  echo $$ >| "$PIDF"
  echo "launch $NAME $(date +%T) pid=$$ loadavg=$(loadavg) head=$sha$extra" >> "$G"
  LAUNCHED="$sha"
  if [ "$lock" = - ]; then
    setsid -w nice -n 19 chrt --idle 0 "$@" > "$LOGF" 2>&1 < /dev/null 5<&- 6>&- 7>&- 8>&- &
  else
    ( v=$BASHPID; printf 'OLD_VPID=%q\nOLD_VSTART=%q\n' "$v" "$(pstart "$v")" >> "$SLOT/run.env"
      exec setsid -w nice -n 19 chrt --idle 0 flock -o -n -E 75 "$lock" "$@" > "$LOGF" 2>&1 < /dev/null 5<&- 6>&- 7>&- 8>&- ) &
  fi
  child=$!
  [ -z "$got" ] || on_signal "$got"
  bgwait
}
# Step 9: the status line; head= the HEAD the run verified, never a HEAD that came after.
status_line() { # RC
  local now; now="$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo '?')"
  if [ -z "${LAUNCHED:-}" ]; then echo "$NAME exit $1 $(date +%T) head=none (not launched; root-head=$now)" >> "$G"
  elif [ "$now" = "$LAUNCHED" ]; then echo "$NAME exit $1 $(date +%T) head=$LAUNCHED" >> "$G"
  else echo "$NAME exit $1 $(date +%T) head=$LAUNCHED root-head=$now (HEAD moved during the run)" >> "$G"; fi
  echo "exit $1" >> "$RUNF"
}
# A run stopped by a signal before or between its steps: the status line, and 128 + the signal.
stopped() { local rc=$((128 + $(kill -l "$got"))); status_line "$rc"; return "$rc"; }

# ---- slots ---------------------------------------------------------------------------------------
lock_free() { [ ! -e "$1" ] || flock -n "$1" true; }
# Finding 13: a run may still be live in slot dir $1: its run.lock is held, or a process its run.env
# names is alive (the launcher that wrote it, this one aside; the verify, which names itself there
# before it takes run.lock). WHO says which.
slot_live() { # SLOT-DIR
  local OLD_NAME="" OLD_OUT="" OLD_SHA="" OLD_PID="" OLD_START="" OLD_VPID="" OLD_VSTART=""
  local -a OLD_PATCHES=()
  WHO=""
  lock_free "$1/run.lock" || { WHO="its run.lock is held"; return 0; }
  [ -f "$1/run.env" ] || return 1
  . "$1/run.env"
  if [ "$OLD_PID" != $$ ] && alive "$OLD_PID" "$OLD_START"; then WHO="run.env's launcher of ${OLD_NAME:-?}, pid $OLD_PID, is alive"; return 0; fi
  if alive "$OLD_VPID" "$OLD_VSTART"; then WHO="run.env's verify of ${OLD_NAME:-?}, pid $OLD_VPID, is alive"; return 0; fi
  return 1
}
# Step 2: SLOT, K set, fd 8 holding slot-K/lock until the launcher exits. Skips slots in TRIED (not
# made ready in this run) and slots whose lease cannot be had (retired). 1: a signal; 2: no slot left.
TRIED=" "
take_slot() { # [K]
  local k p which="all $NSLOTS slots" busy
  [ -z "${1:-}" ] || which="slot $1"
  while :; do
    busy=0
    for k in ${1:-$(seq 1 "$NSLOTS")}; do
      case "$TRIED" in *" $k "*) continue ;; esac
      if ! p=$(sq lease new --owner verify --id "slot-$k" --permanent --exist-ok --purpose "verify slot $k (tools/verify_slot.sh)"); then
        echo "$(date +%T) $NAME: slot $k cannot be used (its lease, above; a retired slot comes back once gc deletes it)" >> "$G"
        continue
      fi
      exec 8>> "$p/lock"
      if flock -n 8 && lock_free "$p/run.lock" && lock_free "$p/vp/lock" && ! slot_live "$p"; then SLOT="$p"; K="$k"; return 0; fi
      exec 8>&-
      busy=1
    done
    [ "$busy" = 1 ] || { say "no usable slot among $which (not made ready in this run:${TRIED% }; or retired): not run"; return 2; }
    echo "$(date +%T) $NAME: $which busy" >> "$G"
    nap 15
    [ -z "$got" ] || return 1
  done
}
took_slot() { # after take_slot: say it, and hand off a run its launcher left there
  say "slot $K: $SLOT"
  [ -f "$SLOT/run.env" ] || return 0
  local OLD_NAME="" OLD_OUT="" OLD_SHA="" OLD_PID="" OLD_START="" OLD_VPID="" OLD_VSTART=""
  local -a OLD_PATCHES=()
  . "$SLOT/run.env"
  if [ -d "$OLD_OUT" ]; then
    echo "handed off by $NAME (slot $K) $(date +%T): its launcher left the run" >> "$OLD_OUT/$OLD_NAME.run.txt"
    handoff "$OLD_NAME" "$OLD_OUT" "$OLD_SHA" "$OLD_OUT/$OLD_NAME.gate.log" "${OLD_PATCHES[@]}" || return 0
  else handoff "$NAME.leftover-$OLD_NAME" "$OUT" "$OLD_SHA" "$G" "${OLD_PATCHES[@]}" || return 0; fi
  say "handed off $OLD_NAME's run, which its launcher left in slot $K"
  rm -f -- "$SLOT/run.env"
}

# Step 6: slot-K made ready at HEAD $1 (WHY set when it cannot be).
prepare_slot() { # SHA
  local sha="$1" h="$SLOT/head" broken d lk users
  local -a locks=()
  WHY=""
  broken=$(scratch lease show "verify/slot-$K" --field broken 2> /dev/null)
  for d in "$h" "$SLOT/vp/tree"; do
    [ -e "$d/.git" ] || continue
    lk=$(git -C "$d" rev-parse --path-format=absolute --git-path index.lock 2> /dev/null) || continue
    [ ! -e "$lk" ] || locks+=("$lk")
  done
  if [ ${#locks[@]} -gt 0 ] || [ -n "$broken" ]; then
    # Only when nothing uses the slot (the launcher's own processes aside, which hold its lock; no
    # launcher's script is a slot's: every one runs from bin/).
    if ! users=$(sq in-use --skip-tree $$ "$h" "$SLOT/vp" "${locks[@]}"); then
      WHY="in use, so ${locks[*]:+its stale ${locks[*]} and }${broken:+its broken trees }left as they are: $(printf '%s' "$users" | head -1)"
      return 1
    fi
    for lk in "${locks[@]}"; do rm -f -- "$lk" && say "removed a stale $lk (slot $K, nothing uses it)"; done
  fi
  if [ -n "$broken" ]; then
    rebuild_slot "$sha" || return 1
  fi
  refresh_head "$sha" || { WHY="${WHY:-could not refresh $h to $sha (see $OUT/$NAME.slot.log)}"; return 1; }
  if [ -n "$broken" ]; then sq lease mark "verify/slot-$K" --fixed > /dev/null; say "slot $K rebuilt (it was marked broken: $broken)"; fi
}
# $1 is a worktree of ROOT's repository, its own top folder (a folder without .git is not: git would
# find the repository around it).
is_tree() { [ -e "$1/.git" ] && [ "$(git -C "$1" rev-parse --show-toplevel 2> /dev/null)" = "$1" ] \
  && [ "$(git -C "$1" rev-parse --path-format=absolute --git-common-dir 2> /dev/null)" = "$(git -C "$ROOT" rev-parse --path-format=absolute --git-common-dir)" ]; }
# How many of ROOT's worktree registrations are at $1.
registrations() { git -C "$ROOT" worktree list --porcelain | grep -cxF "worktree $1"; }
# A tree, or a folder, removed: git worktree remove --force, else by hand (its folders made writable,
# never through a symlink); a registration left by hand is stale, and `worktree add -f` there drops it.
remove_tree() {
  git -C "$ROOT" worktree remove --force "$1" >> "$OUT/$NAME.slot.log" 2>&1 && return 0
  writable "$1"
  rm -rf --one-file-system -- "$1" >> "$OUT/$NAME.slot.log" 2>&1
  [ ! -e "$1" ] && [ ! -L "$1" ]
}
# A broken slot's two trees made anew; vp's build, caches and baselines kept. vp/tree: removed (by
# git, else by hand), then added with -f over the stale registration. head/: never removed first; a
# new worktree head.new is added next to it, the two swap places at once (scratch.py exchange), git
# worktree repair fixes both registrations, then the old tree (now head.new) is removed. A head whose
# .git is broken is first linked back to its registration (git worktree repair), so that the swap
# never leaves two registrations of one path; a head registered but no worktree there (not linkable,
# or no .git at all: a registration gc's prune kept) is left before head.new is added (WHY).
rebuild_slot() { # SHA
  local sha="$1" d="$SLOT/vp/tree" h="$SLOT/head" n="$SLOT/head.new" log="$OUT/$NAME.slot.log"
  if [ -e "$d" ] || [ -L "$d" ]; then remove_tree "$d" || { WHY="could not remove $d to rebuild it"; return 1; }; fi
  if [ -d "$SLOT/vp" ]; then
    git -C "$ROOT" worktree add -q -f --detach "$d" "$sha" >> "$log" 2>&1 || { WHY="could not make $d again"; return 1; }
  fi
  if [ -e "$n" ] || [ -L "$n" ]; then remove_tree "$n" || { WHY="could not remove $n, left by a rebuild before"; return 1; }; fi
  if [ -L "$h" ] || { [ -e "$h" ] && [ ! -d "$h" ]; }; then rm -f -- "$h"; fi   # no folder: only the link (or file) goes
  if [ -e "$h/.git" ] && ! is_tree "$h"; then git -C "$ROOT" worktree repair "$h" >> "$log" 2>&1; fi
  if ! is_tree "$h" && [ "$(registrations "$h")" != 0 ]; then   # with a .git or without one (a registration kept)
    WHY="$h is registered, but is no worktree there (no .git, or one git worktree repair cannot link back, see $log)"; return 1
  fi
  git -C "$ROOT" worktree add -q -f --detach "$n" "$sha" >> "$log" 2>&1 || { WHY="could not add $n"; return 1; }
  [ -e "$h" ] || mkdir -- "$h" || { WHY="could not make $h"; return 1; }   # none yet: an empty folder to swap with
  sq exchange "$n" "$h" >> "$log" || { WHY="could not swap $n and $h (scratch.py exchange)"; return 1; }
  git -C "$ROOT" worktree repair "$h" "$n" >> "$log" 2>&1   # the old tree may be no worktree: its error is expected
  remove_tree "$n" || say "slot $K: its old head, now $n, could not be removed (the next rebuild removes it)"
  is_tree "$h" && [ "$(registrations "$h")" = 1 ] && [ "$(registrations "$n")" = 0 ] \
    || { WHY="$h, rebuilt, is not ROOT's worktree registered once (git worktree list)"; return 1; }
}
# Make slot-K/head exactly ROOT's commit $1, a worktree of ROOT's repository.
refresh_head() {
  local sha="$1" h="$SLOT/head" nm
  if [ ! -e "$h/.git" ]; then git -C "$ROOT" worktree add -q -f --detach "$h" "$sha" >> "$OUT/$NAME.slot.log" 2>&1 || return 1; fi
  [ "$(git -C "$h" rev-parse --path-format=absolute --git-common-dir 2> /dev/null)" = "$(git -C "$ROOT" rev-parse --path-format=absolute --git-common-dir)" ] \
    || { WHY="$h is not a worktree of ROOT's repository"; return 1; }
  { git -C "$h" reset -q --hard && git -C "$h" clean -q -fdx -e /web/node_modules \
    && git -C "$h" checkout -q --detach "$sha" && git -C "$h" reset -q --hard "$sha"; } >> "$OUT/$NAME.slot.log" 2>&1 || return 1
  nm="$(readlink -f "$ROOT/web/node_modules" || true)"
  if [ -d "$nm/.bin" ] && [ -d "$h/web" ] && [ "$(readlink -f "$h/web/node_modules" || true)" != "$nm" ]; then
    ln -sfn "$nm" "$h/web/node_modules"
  fi
  [ "$(git -C "$h" rev-parse HEAD)" = "$sha" ]
}

# An entry of a per-run dir, gone from the slot: removed (its folders made writable first, never
# through a symlink); when it cannot be, moved to slot-K/vp/.stale, so no later run hands it off as
# its own. $2: the log.
drop_entry() {
  writable "$1"
  rm -rf --one-file-system -- "$1" 2>> "$2"
  [ -e "$1" ] || [ -L "$1" ] || return 0
  mkdir -p "$SLOT/vp/.stale" && mv -- "$1" "$SLOT/vp/.stale/$(date +%Y%m%d-%H%M%S)-$$-${1##*/}" \
    && { echo "handoff: could not remove $1: moved to $SLOT/vp/.stale" >> "$2"; return 0; }
  echo "handoff: could not remove $1, nor move it out of the per-run dirs" >> "$2"
}
# Step 8, N2: the run's patches into OUT, frozen (mode 444), since its tree is made clean after:
# NAME.patch for one, NAME.1.patch, NAME.2.patch ... in the order given for more (a copy there
# already is kept); each one's sha256 in NAME.run.txt, "patch SHA256 PATH -> COPY", unless there.
copy_patches() { # NAME OUT GATELOG PATCH...
  local name="$1" out="$2" g="$3" i=0 p dst s line
  shift 3
  for p in "$@"; do
    i=$((i + 1))
    if [ $# = 1 ]; then dst="$out/$name.patch"; else dst="$out/$name.$i.patch"; fi
    if [ ! -e "$dst" ] && [ ! -L "$dst" ]; then
      { ( set -C; cat -- "$p" > "$dst" ) && chmod 444 -- "$dst"; } 2>> "$g" || { echo "handoff: could not copy $p to $dst" >> "$g"; continue; }
    fi
    s=$(sha256sum < "$dst" | cut -d' ' -f1)
    line="patch $s $p -> $dst"
    grep -qxF -- "$line" "$out/$name.run.txt" 2> /dev/null || echo "$line" >> "$out/$name.run.txt"
  done
}
# N2: the slot's tree made clean: the patches undone and the files they made gone (reset --hard,
# clean -fd), its ignored files (the warm build's) kept, so `git status` is clean and a retired slot
# can be gc'd (gc takes a worktree's ignored files only as build outputs: scratch.py's rule K (2),
# BUILD_OUTPUTS; a verify's are web/dist, web/node_modules and __pycache__). $1: the gate log.
clean_tree() {
  [ -e "$SLOT/vp/tree/.git" ] || return 0
  { git -C "$SLOT/vp/tree" reset -q --hard && git -C "$SLOT/vp/tree" clean -q -fd; } >> "$OUT/$NAME.slot.log" 2>&1 \
    || echo "handoff: $SLOT/vp/tree could not be made clean (see $OUT/$NAME.slot.log)" >> "$1"
}
# Step 8: the run's patches (copy_patches); then, unless a run may still be live in the slot (then
# nothing in it is touched: 1), everything a run left in slot-K/vp's per-run dirs, into $2/$1.scratch
# (copied, compared, then dropped from the slot), with HEAD $3's baseline and head-steps (SHA - for
# per-run dirs no run named), the patched tree's expected-failures file ($2/$1.expected_failures.txt),
# and the tree made clean. Sets RUNDIR (the run's logs dir in the copy, when there is exactly one).
handoff() { # NAME OUT SHA GATELOG [PATCH...]
  local name="$1" out="$2" sha="$3" g="$4" vp="$SLOT/vp" dst d e n=0 ef="$SLOT/vp/tree/docs/landing/expected_failures.txt"
  shift 4
  dst="$out/$name.scratch"
  RUNDIR=""
  [ $# = 0 ] || copy_patches "$name" "$out" "$g" "$@"
  if slot_live "$SLOT"; then
    echo "handoff: $name not handed off, slot $K's per-run dirs, caches and tree left as they are: $WHO" | tee -a "$g"
    return 1
  fi
  for d in logs gate/runs gate-steps/runs; do
    [ -d "$vp/$d" ] || continue
    for e in "$vp/$d"/*; do
      [ -e "$e" ] || [ -L "$e" ] || continue
      mkdir -p "$dst/$d"
      if cp -a "$e" "$dst/$d/" && diff -rq --no-dereference "$e" "$dst/$d/${e##*/}" > /dev/null; then
        drop_entry "$e" "$g"
      else
        echo "handoff: $e could not be copied to $dst/$d/: kept in $vp/.stale" >> "$g"
        mkdir -p "$vp/.stale" && mv -- "$e" "$vp/.stale/$(date +%Y%m%d-%H%M%S)-$$-${e##*/}"
      fi
      if [ "$d" = logs ]; then n=$((n + 1)); RUNDIR="$dst/logs/${e##*/}"; fi
    done
  done
  [ "$n" = 1 ] || RUNDIR=""
  if [ "$sha" != - ]; then
    for d in gate-baseline head-steps; do
      for e in "$vp/$d/$sha".txt "$vp/$d/$sha"-*; do
        [ -e "$e" ] && mkdir -p "$dst/$d" && cp -a "$e" "$dst/$d/"
      done
    done
    [ ! -f "$ef" ] || [ -e "$out/$name.expected_failures.txt" ] || cp -- "$ef" "$out/$name.expected_failures.txt"
  fi
  clean_tree "$g"
  return 0
}
# Before the launch, unless a run may still be live in the slot: per-run dirs no run.env named (a run
# before this one could not drop them) are handed off as NAME.leftover; slot-K/vp/.stale is tried again.
sweep_slot() {
  local d e n=0
  RUNDIR=""
  if slot_live "$SLOT"; then say "slot $K: per-run dirs and .stale left as they are: $WHO"; return 0; fi
  for d in logs gate/runs gate-steps/runs; do for e in "$SLOT/vp/$d"/*; do { [ -e "$e" ] || [ -L "$e" ]; } && n=$((n + 1)); done; done
  if [ "$n" -gt 0 ]; then
    handoff "$NAME.leftover" "$OUT" - "$G"
    say "handed off $n per-run dir(s) left in slot $K (no run named them) into $OUT/$NAME.leftover.scratch"
  fi
  for e in "$SLOT/vp/.stale"/*; do
    [ -e "$e" ] || [ -L "$e" ] || continue
    writable "$e"
    rm -rf --one-file-system -- "$e" 2> /dev/null || say "still in slot $K, not removable: $e"
  done
  RUNDIR=""
}
# HEAD's caches in slot-K/vp for any HEAD but $1 (one baseline and head-steps per HEAD): dropped,
# unless a run may still be live in the slot.
drop_old_caches() {
  local e
  if slot_live "$SLOT"; then echo "slot $K: caches of other HEADs left as they are: $WHO" >> "$G"; return 0; fi
  for e in "$SLOT/vp/gate-baseline"/* "$SLOT/vp/head-steps"/*; do
    [ -e "$e" ] || [ -L "$e" ] || continue
    case "${e##*/}" in "$1".txt|"$1"-*) ;; *) writable "$e"; rm -rf --one-file-system -- "$e" ;; esac
  done
}

# Step 4: gc after the gate, at nice 19 and idle IO, bounded; a signal stops it at a record boundary.
run_gc() {
  nice -n 19 ionice -c 3 python3 -I "$SCRATCH_PY" --root "$SCR" --repo "$ROOT" gc --max-seconds "$GC_SECONDS" > "$OUT/$NAME.gc.log" 2>&1 < /dev/null &
  child=$!
  [ -z "$got" ] || on_signal "$got"
  RC=0
  bgwait
  if [ "$RC" = 0 ]; then say "$(grep '^gc: ' "$OUT/$NAME.gc.log" | head -1)"
  else say "gc exit $RC (see $OUT/$NAME.gc.log): the run goes on"; fi
  local pl   # its prune's line too, when the prune was skipped, failed, or kept a registration or a lock
  pl="$(grep '^git worktree prune' "$OUT/$NAME.gc.log" | grep -E 'skipped|kept|failed|stays' | head -1)"
  [ -z "$pl" ] || say "$pl"
}

run_verify() { # NAME OUTDIR [--slot K] -- ARGS...
  local name="$1" outdir="$2" want="" a sha rc prev="" r
  shift 2
  if [ "${1:-}" = --slot ]; then
    want="${2:-}"; [[ "$want" =~ ^[1-9][0-9]*$ ]] || die "--slot needs a slot number"; shift 2
  fi
  [ "${1:-}" = -- ] || die "usage: verify_slot.sh run NAME OUTDIR [--slot K] -- [verify_patch args] PATCH..."
  shift
  local -a vargs=() patches=()
  for a in "$@"; do   # patch files absolute: the verify's sha256 and the run record name them
    if [ -f "$a" ] && [ "$prev" != --test-pkg ] && [ "$prev" != --shipped-pkg ]; then a="$(realpath "$a")"; patches+=("$a"); fi
    vargs+=("$a"); prev="$a"
  done
  [ ${#patches[@]} -gt 0 ] || die "give the patch file(s) after --"
  tmpdir_guard
  prepare_out "$name" "$outdir"
  cd -- "$OUT" || die "cannot work in $OUT"   # every path is absolute now; a caller's directory in a slot is let go
  LAUNCHED=""
  trap 'on_signal TERM' TERM; trap 'on_signal INT' INT; trap 'on_signal HUP' HUP
  # 2. a slot
  take_slot "$want"; r=$?
  [ "$r" = 0 ] || { [ "$r" = 1 ] && { stopped; return; }; status_line 2; return 2; }
  took_slot
  # 3. the start gate; 4. gc
  gate "$G" "$NAME" || { stopped; return; }
  run_gc
  [ -z "$got" ] || { stopped; return; }
  # 5. EXPECT_HEAD; 6. the slot made ready, else marked broken and the next one tried
  sha=$(git -C "$ROOT" rev-parse HEAD)
  if [ -n "${EXPECT_HEAD:-}" ] && [ "$sha" != "$EXPECT_HEAD" ]; then
    echo "HEAD moved $NAME $(date +%T): $sha, expected $EXPECT_HEAD; not launched" >> "$G"
    echo "exit 3 (HEAD moved: $sha, expected $EXPECT_HEAD)" >> "$RUNF"
    return 3
  fi
  while ! prepare_slot "$sha"; do
    say "slot $K could not be made ready: $WHY; marked broken (the next run there rebuilds it); trying another"
    sq lease mark "verify/slot-$K" --broken "$(date -u +%FT%TZ) $WHY" > /dev/null
    exec 8>&-
    TRIED="$TRIED$K "
    take_slot "$want"; r=$?
    [ "$r" = 0 ] || { [ "$r" = 1 ] && { stopped; return; }; status_line 2; return 2; }
    took_slot
  done
  cmp -s "$SELF" "$SLOT/head/tools/verify_slot.sh" 2> /dev/null \
    || say "note: this launcher ($SELF) is not HEAD $sha's tools/verify_slot.sh (HEAD moved since bin/ was made HEAD's)"
  sweep_slot
  [ -z "$got" ] || { stopped; return; }
  { printf 'OLD_NAME=%q\nOLD_OUT=%q\nOLD_SHA=%q\nOLD_PID=%q\nOLD_START=%q\n' "$NAME" "$OUT" "$sha" "$$" "$(pstart $$)"
    printf 'OLD_PATCHES=(%s)\n' "$(printf '%q ' "${patches[@]}")"; } > "$SLOT/run.env"
  # 7. the verify
  RC=0
  launch "$sha" " slot=$K" "$SLOT/run.lock" -- env VERIFY_PATCH_DIR="$SLOT/vp" bash "$SLOT/head/tools/verify_patch.sh" "${vargs[@]}"
  rc=$RC
  # 8. the hand-off (the patches, the per-run dirs, the expected-failures file, the tree made clean)
  handoff "$NAME" "$OUT" "$sha" "$G" "${patches[@]}" && drop_old_caches "$sha"
  rm -f -- "$SLOT/run.env"
  local exp="$OUT/$NAME.expected_failures.txt" rescore="$OUT/$NAME.verify.rescore.log" cmd
  # Only the step lines' log paths are mapped (the paths the scorer opens, read with its V_STEP): every
  # other line stays as printed, so a gate line in a step's tail is the step log's to the byte (#273).
  A="$SLOT/vp/" B="$OUT/$NAME.scratch/" awk '{ out = "" } /^  (ok|FAIL)  +[a-z][a-z0-9-]* \(log: / { while ((i = index($0, ENVIRON["A"])) > 0) {
    out = out substr($0, 1, i - 1) ENVIRON["B"]; $0 = substr($0, i + length(ENVIRON["A"])) } } { print out $0 }' "$LOGF" > "$rescore"
  if [ -n "$RUNDIR" ]; then
    cmd="python3 -I $(printf %q "$SLOT/head/tools/landing/expected_failures.py") $(printf %q "$RUNDIR") --expected $(printf %q "$exp") --verify-log $(printf %q "$rescore")"
  else
    cmd="(none: the verify left no one logs dir; see $LOGF)"
  fi
  {
    echo "slot $K $SLOT"
    echo "head $sha"
    echo "verify_patch.sh $(sha256sum < "$SLOT/head/tools/verify_patch.sh" | cut -d' ' -f1) (slot $K's head, HEAD's)"
    echo "logs $RUNDIR"
    echo "rescore $cmd"
    echo "  (the scorer is HEAD $sha's: slot $K's head until its next run; any checkout of $sha after)"
  } >> "$RUNF"
  [ "$rc" != 75 ] || say "the slot's run.lock was held at the launch (exit 75): nothing ran"
  say "re-score: $cmd"
  status_line "$rc"
  return "$rc"
}

run_gated() { # NAME OUTDIR -- CMD...
  [ $# -ge 4 ] && [ "$3" = -- ] || die "usage: verify_slot.sh gated NAME OUTDIR -- CMD [ARGS...]"
  local name="$1" outdir="$2" sha
  shift 3
  prepare_out "$name" "$outdir"
  LAUNCHED=""
  trap 'on_signal TERM' TERM; trap 'on_signal INT' INT; trap 'on_signal HUP' HUP
  gate "$G" "$NAME" || { stopped; return; }
  sha=$(git -C "$ROOT" rev-parse HEAD)
  if [ -n "${EXPECT_HEAD:-}" ] && [ "$sha" != "$EXPECT_HEAD" ]; then
    echo "HEAD moved $NAME $(date +%T): $sha, expected $EXPECT_HEAD; not launched" >> "$G"
    echo "exit 3 (HEAD moved: $sha, expected $EXPECT_HEAD)" >> "$RUNF"
    return 3
  fi
  echo "head $sha" >> "$RUNF"
  RC=0
  launch "$sha" "" - -- "$@"
  status_line "$RC"
  return "$RC"
}

show_status() {
  local d k s b
  echo "verify_slot: ROOT $ROOT (from $ROOT_SOURCE); slots under $SCR/verify"
  for d in "$SCR"/verify/slot-*; do
    [ -d "$d" ] || continue
    k=${d##*/slot-}
    if (exec 8>> "$d/lock"; flock -n 8) && lock_free "$d/run.lock" && lock_free "$d/vp/lock" && ! slot_live "$d"; then s=free; else s=busy; fi
    b=$(scratch lease show "verify/slot-$k" --field broken 2> /dev/null)
    echo "slot $k: $s${b:+, BROKEN ($b)}, head $(git -C "$d/head" rev-parse --short HEAD 2>/dev/null || echo none)$([ -f "$d/run.env" ] && echo ", a run's hand-off pending ($d/run.env)")"
  done
  if bin_current "$(git -C "$ROOT" rev-parse --verify -q HEAD)"; then echo "launcher: $SCR/bin/verify_slot.sh, HEAD's"
  else echo "launcher: $SCR/bin/verify_slot.sh, not HEAD's (the next run or gated makes it HEAD's)"; fi
  echo "(sizes and holder pids: python3 -I $HERE/scratch.py status)"
}

# ---- the self-test -------------------------------------------------------------------------------
self_test() {
  # --stop and --parent: given only to the runs of this test that (v) and (x) start (stop_here).
  CHECK_STOP=""; CHECK_PARENT=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --stop) [ $# -ge 2 ] || die "self-test: --stop needs fail-X, wait-X or pass-X"; CHECK_STOP="$2"; shift 2 ;;
      --parent) [ $# -ge 2 ] || die "self-test: --parent needs 'PID START'"; CHECK_PARENT="$2"; shift 2 ;;
      *) die "self-test: unknown argument $1 (--check [--stop fail-X|wait-X|pass-X] [--parent 'PID START'])" ;;
    esac
  done
  bash -n "$0" || die "self-test: syntax"
  . "$HERE/provenance/git_env.sh" && vigil_git_own_repo || die "self-test: tools/provenance/git_env.sh"
  local t; t=$(mktemp -d "${TMPDIR:-/tmp}/verify_slot_check.XXXXXX") || die "mktemp"
  local repo="$t/repo" scr="$t/scratch" out="$t/out" rc h1 h2 h3 h4 s1 s2 sg f n ino
  fail() { echo "verify_slot self-test: $* (fixtures kept in $t)" >&2; exit 1; }
  g() { git -C "$repo" -c user.name=verify_slot -c user.email=verify_slot@localhost "$@"; }
  facts() { sed -n "s/^$2=//p" "$1"; }
  # A launcher started as $1: this file (vs), bin/'s copy (vsb), or slot 1's head's, HEAD's (vsh).
  vsx() { local script="$1"; shift; env -u TMPDIR PATH="$t/bin:$PATH" VIGIL_ROOT="$repo" VIGIL_SCRATCH_ROOT="$scr" GATED_SAMPLES=1 GATED_INTERVAL=0 \
    GATED_MEAN_BELOW=100000 GATED_DISK_FLOOR=0 bash "$script" "$@"; }
  vs() { vsx "$SELF" "$@"; }
  vsb() { vsx "$scr/bin/verify_slot.sh" "$@"; }
  vsh() { vsx "$s1/head/tools/verify_slot.sh" "$@"; }
  sc() { PATH="$t/bin:$PATH" python3 -I "$HERE/scratch.py" --root "$scr" --repo "$repo" "$@" 2> /dev/null; }
  fds() { ls -l "/proc/$1/fd" 2> /dev/null | sed -n 's/.* -> //p'; }   # what process $1's fds are open on
  # A run $3 started in the background (job $2) whose verify waits on $1: once it is there, its
  # launcher's pid (its NAME.pid) is recorded with its start time in $t/launchers.
  started() {
    local lp
    until [ -e "$1.started" ] || ! kill -0 "$2" 2>/dev/null; do sleep 0.1; done; [ -e "$1.started" ] || fail "the run $3 ended before its verify started"
    lp=$(cat "$out/$3.pid" 2> /dev/null) && [ -n "$lp" ] && echo "$lp $(pstart "$lp")" >> "$t/launchers"
    return 0
  }
  # One trap for every way the test ends (its end, a fail(), SIGTERM, SIGINT, SIGHUP): what it
  # started goes with it, each with SIGTERM:
  # - each launcher still running (its NAME.pid, a job of this shell or a job's child): it stops its
  #   verify's whole session and hands its run off, as (g) proves; its job then ends with it;
  # - each stub verify still alive (its pid and start time in its facts), in its session (its flock
  #   and itself): the orphan of (h), whose launcher is gone;
  # - each lock holder, user of a slot and run of itself it started (with its start time in
  #   $t/helpers), while still a job of this shell.
  # Then it waits for all of them, 30 s at most (a launcher found late is signalled then), and says
  # what is left. A pid is signalled only while it is the test's own: the start time recorded for it
  # (a helper's, a launcher's from started(), a stub's in its facts) is its start time now, and a
  # helper or launcher is a job of this shell (a pid not yet waited for is never used again) or a
  # job's child (a launcher started() has not recorded yet: its start time when reap first sees it).
  # A group is signalled only when it is the process's own: a helper that leads its group (setsid),
  # a stub whose pgid is its sid (its session's, led by its flock) and not the test's own group. A
  # stub also ends by itself once this test's process is gone (STUB_TEST), should it be killed with
  # SIGKILL, when no trap runs.
  export STUB_TEST="$$ $(pstart $$)"
  helper() { echo "$1 $(pstart "$1")" >> "$t/helpers"; }
  stubs_alive() { local f; for f in "$t"/*.facts; do [ -f "$f" ] && alive "$(facts "$f" pid)" "$(facts "$f" start)" && facts "$f" pid; done; }
  ppid_of() { local s; { read -r s < "/proc/$1/stat"; } 2> /dev/null || return 0; s=${s##*) }; echo "$s" | cut -d' ' -f2; }
  pgid_of() { local s; { read -r s < "/proc/$1/stat"; } 2> /dev/null || return 0; s=${s##*) }; echo "$s" | cut -d' ' -f3; }
  # reap's three kinds of SIGTERM, one round each. kill_helpers JOBS FILE: each "pid start" of FILE
  # that is a job (in JOBS) and alive with that start time; its group when it leads one.
  kill_helpers() {
    local p s
    [ -f "$2" ] || return 0
    while read -r p s; do
      case "$1" in *" $p "*) ;; *) continue ;; esac
      alive "$p" "$s" || continue
      if [ "$(pgid_of "$p")" = "$p" ]; then kill -TERM -- "-$p" 2> /dev/null || true; else kill -TERM "$p" 2> /dev/null || true; fi
    done < "$2"
  }
  # kill_launchers JOBS RECORD PIDFILE...: each launcher a PIDFILE names that is a job or a job's
  # child, alive with the start time RECORD has for it (or, not in it, the one it has when first
  # seen here, then recorded); once each (REAPED).
  kill_launchers() {
    local jobs="$1" rec="$2" f p s
    shift 2
    for f in "$@"; do
      p=$(cat "$f" 2> /dev/null) || continue
      [ -n "$p" ] || continue
      case "$REAPED" in *" $p "*) continue ;; esac
      case "$jobs" in *" $p "*|*" $(ppid_of "$p") "*) ;; *) continue ;; esac
      s=$(sed -n "s/^$p //p" "$rec" 2> /dev/null | tail -1)
      if [ -z "$s" ]; then s=$(pstart "$p"); [ -n "$s" ] && echo "$p $s" >> "$rec"; fi
      alive "$p" "$s" || continue
      kill -TERM "$p" 2> /dev/null || true; REAPED="$REAPED$p "
    done
  }
  # kill_stubs OWN_PGID FACTS...: each stub alive with the start time in its facts; its session's
  # group when its pgid is its sid and not OWN_PGID, else it alone.
  kill_stubs() {
    local own="$1" f p g
    shift
    for f in "$@"; do
      [ -f "$f" ] && alive "$(facts "$f" pid)" "$(facts "$f" start)" || continue
      p=$(facts "$f" pid); g=$(facts "$f" pgid)
      if [ -n "$g" ] && [ "$g" = "$(facts "$f" sid)" ] && [ "$g" != "$own" ]; then kill -TERM -- "-$g" 2> /dev/null || true
      else kill -TERM "$p" 2> /dev/null || true; fi
    done
  }
  # Its wait is bounded by the clock (SECONDS), not by a count of rounds: a round's checks take
  # longer on a loaded machine, and 300 rounds there outlast a 60 s lock holder.
  reap() {
    local end left own
    trap - EXIT INT TERM HUP
    own=$(pgid_of $$); REAPED=" "; end=$((SECONDS + 30))
    kill_helpers " $(echo $(jobs -p)) " "$t/helpers"
    while :; do
      kill_launchers " $(echo $(jobs -p)) " "$t/launchers" "$out"/*.pid
      kill_stubs "$own" "$t"/*.facts
      left=$(jobs -rp; stubs_alive)
      [ -n "$left" ] && [ "$SECONDS" -lt "$end" ] || break
      sleep 0.1
    done
    if [ -n "$left" ]; then echo "verify_slot self-test: what it started has not ended 30 s after SIGTERM: $(echo $left)" >&2; return 1; fi
    wait 2> /dev/null
    return 0
  }
  trap reap EXIT; trap 'reap; exit 129' HUP; trap 'reap; exit 130' INT; trap 'reap; exit 143' TERM
  # What is still alive, by `ps -p`, of the processes the self-test in folder $1 started: each stub
  # verify and its session's flock (pid and sid in its facts) and each launcher (NAME.pid), whose
  # command names one of the test's paths (a pid used again since is another process's), and each
  # lock holder, user and run of itself it started (pid and start time in its helpers file).
  survivors() {
    local pids p s
    pids=$(sed -n 's/^\(pid\|sid\)=//p' "$1"/*.facts 2> /dev/null; cat "$1"/out/*.pid 2> /dev/null)
    [ -z "$pids" ] || ps -o pid=,args= -p "$(echo $pids | tr ' ' ,)" | grep -F "$1/" || true
    [ -f "$1/helpers" ] || return 0
    while read -r p s; do alive "$p" "$s" && ps -o pid=,args= -p "$p"; done < "$1/helpers"
    return 0
  }
  # The end of a run that passed: once its trap has reaped, nothing it started is alive (ps -p);
  # its fixtures removed. $1: what the OK line adds.
  finish() {
    local left
    reap || fail "the self-test's own processes did not end"
    left=$(survivors "$t")
    [ -z "$left" ] || fail "processes the self-test started outlive it: $left"
    find "$t" -type d -exec chmod u+w {} + 2> /dev/null
    rm -rf --one-file-system -- "$t"
    echo "verify_slot self-test: OK$1"
  }
  # (v)'s and (x)'s runs of this test stop on purpose at one of its points, as --stop asks: fail-X
  # with a fail() there, pass-X passed there (finish), wait-X waiting there for (v)'s SIGTERM or
  # SIGKILL, but only while the test that started it lives (--parent: its pid and start time),
  # 120 s at most: then it fails, and its trap reaps what it started. So a SIGKILL to the outer
  # test (pid alone, no trap) leaves no run of it waiting.
  stop_here() {
    local end
    case "$CHECK_STOP" in
      "fail-$1") fail "stopped at ($1) as --stop asks" ;;
      "pass-$1") finish " (to ($1), as --stop asks)"; exit 0 ;;
      "wait-$1") : > "$t/stopped"; end=$((SECONDS + 120))
        while [ "$SECONDS" -lt "$end" ]; do
          [ -z "$CHECK_PARENT" ] || alive "${CHECK_PARENT%% *}" "${CHECK_PARENT#* }" \
            || fail "stopped at ($1): the test that started this one is gone"
          sleep 0.1
        done
        fail "stopped at ($1) for 120 s: no signal came" ;;
    esac
  }
  # Pinned to the programs this stands in for: verify_patch's TMPDIR limit, and its scratch layout
  # (the stub below writes the same dirs), scratch.py's slot owner; this launch and gc lines.
  [ "$(sed -n 's/^TMPDIR_MAX=\([0-9]*\)$/\1/p' "$HERE/verify_patch.sh")" = "$TMPDIR_MAX" ] || fail "TMPDIR_MAX is not tools/verify_patch.sh's"
  for s in 'LOG="$SCRATCH/logs/$sha-$(date +%H%M%S)"' 'base_blocks="$SCRATCH/gate-baseline/$(git -C "$ROOT" rev-parse HEAD).txt"' \
           'STEPS_HOME="$SCRATCH/gate-steps"' 'GATE_DIR="${GATE_HOME:-$SCRATCH/gate}"' 'HEAD_STEPS="$SCRATCH/head-steps/$(git -C "$ROOT" rev-parse HEAD)-' \
           'echo "verify_patch: HEAD $sha + ${patches[*]}"' 'echo "  FAIL  $name (log: $LOG/$name.log)"' 'exec 9>"$SCRATCH/lock"' \
           'TREE="$SCRATCH/tree"' '[ ! -e "$TREE/.git" ]'; do
    grep -qF "$s" "$HERE/verify_patch.sh" || fail "tools/verify_patch.sh no longer has '$s' (the layout the hand-off copies)"
  done
  grep -q '^PERMANENT_OWNER = "verify"' "$HERE/scratch.py" || fail "tools/scratch.py's permanent owner is not verify"
  # The launch itself (a caller already at nice 19 or idle class would pass the facts check below).
  [ "$(grep -c '^      exec setsid -w nice -n 19 chrt --idle 0 flock -o -n -E 75 "\$lock" "\$@" > "\$LOGF" 2>&1 < /dev/null 5<&- 6>&- 7>&- 8>&- ) &$' "$0")" = 1 ] \
    && [ "$(grep -c '^    ( v=\$BASHPID; printf '"'"'OLD_VPID=%q\\nOLD_VSTART=%q\\n'"'"' "\$v" "\$(pstart "\$v")" >> "\$SLOT/run.env"$' "$0")" = 1 ] \
    && [ "$(grep -c '^    setsid -w nice -n 19 chrt --idle 0 "\$@" > "\$LOGF" 2>&1 < /dev/null 5<&- 6>&- 7>&- 8>&- &$' "$0")" = 1 ] \
    || fail "the launch is not setsid, nice 19, idle class, stdin /dev/null, without the launcher's fds (a run's under flock -o run.lock, its pid in run.env first)"
  [ "$(grep -c '^  nice -n 19 ionice -c 3 python3 -I "\$SCRATCH_PY" --root "\$SCR" --repo "\$ROOT" gc --max-seconds "\$GC_SECONDS" > "\$OUT/\$NAME.gc.log" 2>&1 < /dev/null &$' "$0")" = 1 ] \
    || fail "gc is not at nice 19 and idle IO, bounded by --max-seconds"
  [ "$(grep -c '^  err=\$(python3 -I "\$new/scratch.py" --root "\$SCR" --repo "\$ROOT" exchange "\$new" "\$SCR/bin" 2>&1 > /dev/null) || ' "$0")" = 1 ] \
    && [ "$(grep -c '^  sq exchange "\$n" "\$h" >> "\$log" || ' "$0")" = 1 ] || fail "bin/ or a slot's head is not swapped in with scratch.py exchange"
  [ "$(root_from /x/code/target-a/l1/code/target-verify/tree)" = /x ] || fail "root_from does not cut at the first /code/target-"
  [ "$(root_from /srv/u/wt)" = /srv/u/wt ] || fail "root_from changed a path without /code/target-"

  mkdir -p "$repo/tools/landing" "$repo/docs/landing" "$repo/web" "$out" "$t/bin"
  # The self-test's docker (scratch.py asks docker for running containers' mounts): none.
  printf '#!/bin/sh\nexit 0\n' > "$t/bin/docker"; chmod +x "$t/bin/docker"
  git init -q "$repo"
  # The stub verify_patch.sh: verify_patch's scratch layout and lines, the facts of how it ran.
  cat > "$repo/tools/verify_patch.sh" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SCRATCH="$(realpath -m "${VERIFY_PATCH_DIR:-$ROOT/code/target-verify}")"
TREE="$SCRATCH/tree"
sid=$(ps -o sid= -p $$ | tr -d ' ')
{ echo "path=$0"; echo "root=$ROOT"; echo "head=$(git -C "$ROOT" rev-parse HEAD)"; echo "vpd=$SCRATCH"
  echo "nice=$(sed 's/.*) //' /proc/$$/stat | cut -d' ' -f17)"; echo "policy=$(chrt -p $$ | head -1)"; echo "stdin=$(readlink /proc/$$/fd/0)"
  echo "pid=$$"; echo "start=$(sed 's/.*) //' /proc/$$/stat | cut -d' ' -f20)"; echo "pgid=$(ps -o pgid= -p $$ | tr -d ' ')"; echo "sid=$sid"
  echo "leader=$(cat /proc/$sid/comm)"
  echo "runlock_fds=$(ls -l /proc/$$/fd | grep -c 'run\.lock$' || true)"
  echo "launcher_fds=$(ls -l /proc/$$/fd | grep -cE '/(lock|\.bin\.lock|scratch\.py)( \(deleted\))?$' || true)"; echo "cwd=$(readlink /proc/$$/cwd)"
  echo "gpu_skip=${VIGIL_OPTICS_SKIP_GPU_TESTS-unset}"; echo "build_jobs=${CARGO_BUILD_JOBS-unset}"; } > "$STUB_FACTS"
mkdir -p "$SCRATCH/logs" "$SCRATCH/build"
exec 9>"$SCRATCH/lock"
flock 9
sha=$(git -C "$ROOT" rev-parse --short HEAD); full=$(git -C "$ROOT" rev-parse HEAD)
[ -e "$TREE/.git" ] || git -C "$ROOT" worktree add -q --detach "$TREE" "$full"
git -C "$TREE" reset -q --hard; git -C "$TREE" clean -q -fdx; git -C "$TREE" checkout -q --detach "$full"; git -C "$TREE" reset -q --hard "$full"
mkdir -p "$SCRATCH/gate-baseline" "$SCRATCH/head-steps/$full-0123456789ab" "$SCRATCH/gate/runs/$sha+tree-1" "$SCRATCH/gate-steps/runs/$sha+tree-1"
[ -f "$SCRATCH/gate-baseline/$full.txt" ] || echo "# gate steps: integrity,clones,perception-sync,humans-sync,devices-sync" > "$SCRATCH/gate-baseline/$full.txt"
echo ok > "$SCRATCH/head-steps/$full-0123456789ab/safety-check.status"
for p in "$@"; do git -C "$TREE" apply "$p"; done
mkdir -p "$TREE/web/dist"; echo built > "$TREE/web/dist/obj"; echo junk > "$TREE/untracked.txt"   # an ignored build file; a file no one tracks
[ -z "${STUB_OUTSIDE:-}" ] || ln -s "$STUB_OUTSIDE" "$SCRATCH/gate/runs/outside-link"   # a per-run dir holding a symlink out of the slot
echo "verify_patch: HEAD $sha + $*"
echo $(( $(cat "$SCRATCH/build/count" 2>/dev/null || echo 0) + 1 )) > "$SCRATCH/build/count"
# It waits for $STUB_WAIT while the self-test that started it lives (STUB_TEST: its pid and start
# time), never longer: a test killed with SIGKILL, whose trap never runs, leaves no verify waiting.
test_alive() { local s; [ -n "${STUB_TEST:-}" ] || return 0; { read -r s < "/proc/${STUB_TEST%% *}/stat"; } 2> /dev/null || return 1; s=${s##*) }
  [ "${s%% *}" != Z ] && [ "$(echo "$s" | cut -d' ' -f20)" = "${STUB_TEST#* }" ]; }
if [ -n "${STUB_WAIT:-}" ]; then
  touch "$STUB_WAIT.started"
  while [ ! -e "$STUB_WAIT" ]; do test_alive || { echo "verify_patch (stub): its self-test is gone" >&2; exit 1; }; sleep 0.1; done
fi
LOG="$SCRATCH/logs/$sha-$(date +%H%M%S)"
mkdir -p "$LOG/ro"
echo "gl ok" > "$LOG/browser-gl.log"; echo "  ok    browser-gl"
echo "a planted failure" > "$LOG/landing-tests.log"; echo "  FAIL  landing-tests (log: $LOG/landing-tests.log)"
echo "read-only" > "$LOG/ro/f"; chmod 555 "$LOG/ro"
echo "gate step" > "$SCRATCH/gate-steps/runs/$sha+tree-1/t2-window.log"
# The gate step: one block the patch adds, its message a path in the slot's tree, as a ratchet line
# can carry one (#273): the gate run's ratchet.log, then gate-integrity's log, its line and its tail.
blk="BLOCK   N-01 integrity: planted: $TREE/web/README is planted (new)"
echo "$blk" > "$SCRATCH/gate/runs/$sha+tree-1/ratchet.log"
: > "$SCRATCH/gate/runs/$sha+tree-1/summary.txt"
printf 'HEAD already blocks on 0 line(s); this patch adds 1\n%s\n' "$blk" > "$LOG/gate-integrity.log"
echo "  FAIL  gate-integrity (log: $LOG/gate-integrity.log)"; tail -20 "$LOG/gate-integrity.log"
echo "verify_patch: FAIL"
exit 1
STUB
  cp "$HERE/landing/expected_failures.py" "$repo/tools/landing/"
  # HEAD's launcher and scratch.py: this file and its scratch.py (bin/ is made of HEAD's).
  cp "$SELF" "$repo/tools/verify_slot.sh"; cp "$HERE/scratch.py" "$repo/tools/scratch.py"
  sed -n '/^#/p' "$HERE/../docs/landing/expected_failures.txt" > "$repo/docs/landing/expected_failures.txt"
  echo "stub" > "$repo/web/README"
  echo "/web/dist/" > "$repo/.gitignore"
  g add -A && g commit -q -m one || fail "could not make the self-test repository"
  h1=$(g rev-parse HEAD)
  echo "step:landing-tests | the stub verify fails it | #258" >> "$repo/docs/landing/expected_failures.txt"
  echo "gate:N-01 integrity: planted | the stub verify's block, its message a path in the slot | #273" >> "$repo/docs/landing/expected_failures.txt"
  g diff > "$t/p1.patch"
  g checkout -q docs/landing/expected_failures.txt
  printf 'diff --git a/web/NEW b/web/NEW\nnew file mode 100644\n--- /dev/null\n+++ b/web/NEW\n@@ -0,0 +1 @@\n+new\n' > "$t/p2.patch"
  # A read-only folder outside every slot, which a per-run dir links to (STUB_OUTSIDE).
  mkdir -p "$t/outside"; echo kept > "$t/outside/f"; chmod 444 "$t/outside/f"; chmod 555 "$t/outside"
  # A released lease the run's gc must delete.
  f=$(sc lease new --owner tester --purpose "done build") || fail "lease new"
  sc lease release "$f" > /dev/null || fail "lease release"

  # ROOT: a wrong override is refused before anything; a long TMPDIR too.
  rc=0; VIGIL_ROOT="$repo/tools" bash "$0" status > /dev/null 2> "$t/root.err" || rc=$?
  [ "$rc" = 2 ] && grep -q "ROOT $repo/tools (from VIGIL_ROOT) is not a git checkout's top folder" "$t/root.err" || fail "a wrong VIGIL_ROOT was taken ($rc)"
  rc=0; env TMPDIR="/$(printf '%045d' 0)" VIGIL_ROOT="$repo" VIGIL_SCRATCH_ROOT="$scr" bash "$0" run tmp "$out" -- "$t/p1.patch" 2> "$t/tmp.err" || rc=$?
  [ "$rc" = 2 ] && grep -q "TMPDIR is 46 bytes" "$t/tmp.err" && [ ! -e "$out/tmp.gate.log" ] && [ ! -e "$scr/bin" ] || fail "a 46-byte TMPDIR was not refused first ($rc)"

  # (a) a run: the slot's own (HEAD's) verify_patch at nice 19, idle class, in its own session under
  # flock(1) holding run.lock (the verify itself holds no fd of it); the gate, then gc; the exit
  # status and gated_run's lines; the hand-off the real scorer re-scores; run.txt from the start.
  # The first run, from a checkout: bin/ installed from HEAD (mode 444) and the run re-executed there.
  # Its verify left a symlink to a read-only folder outside the slot in a per-run dir (STUB_OUTSIDE).
  rc=0; EXPECT_HEAD=$h1 STUB_FACTS="$t/a1.facts" STUB_OUTSIDE="$t/outside" vs run a1 "$out" -- "$t/p1.patch" > "$t/a1.out" 2>&1 || rc=$?
  [ "$rc" = 1 ] || fail "run a1: exit $rc, not the verify's 1 ($(cat "$t/a1.out"))"
  s1="$scr/verify/slot-1"; s2="$scr/verify/slot-2"
  grep -q "^verify_slot: ROOT $repo (from VIGIL_ROOT); scratch root $scr$" "$out/a1.gate.log" || fail "the gate log does not name ROOT"
  cmp -s "$scr/bin/verify_slot.sh" "$repo/tools/verify_slot.sh" && cmp -s "$scr/bin/scratch.py" "$repo/tools/scratch.py" \
    && [ "$(stat -c %a "$scr/bin/verify_slot.sh") $(stat -c %a "$scr/bin/scratch.py")" = "444 444" ] && [ -z "$(find "$scr" -maxdepth 1 -name '.bin.new.*')" ] \
    || fail "the first run did not install bin/ from HEAD (HEAD's two files, mode 444, no .bin.new left)"
  grep -qxF "verify_slot: launcher $scr/bin/verify_slot.sh (started as $SELF): bin/ installed from HEAD $h1" "$out/a1.gate.log" \
    && grep -qF "verify_slot.sh $(sha256sum < "$SELF" | cut -d" " -f1) ($scr/bin/verify_slot.sh, at the start)" "$out/a1.run.txt" \
    && grep -qF "scratch.py $(sha256sum < "$repo/tools/scratch.py" | cut -d" " -f1) ($scr/bin/scratch.py, opened with the launcher)" "$out/a1.run.txt" \
    || fail "the run was not re-executed from bin/ (its gate log and run.txt)"
  [ "$(facts "$t/a1.facts" launcher_fds)" = 0 ] && [ "$(facts "$t/a1.facts" cwd)" = "$out" ] \
    || fail "the verify holds a launcher's fd (slot lock, .bin.lock, scratch.py), or does not work in OUTDIR"
  # N2: the patch frozen in OUTDIR, its sha256 in run.txt; the slot's tree clean, its ignored build kept.
  cmp -s "$out/a1.patch" "$t/p1.patch" && [ "$(stat -c %a "$out/a1.patch")" = 444 ] \
    && grep -qxF "patch $(sha256sum < "$t/p1.patch" | cut -d' ' -f1) $t/p1.patch -> $out/a1.patch" "$out/a1.run.txt" \
    || fail "the run's patch is not in OUTDIR as a1.patch, mode 444, its sha256 in run.txt"
  [ -z "$(git -C "$s1/vp/tree" status --porcelain)" ] && [ -f "$s1/vp/tree/web/dist/obj" ] && [ ! -e "$s1/vp/tree/untracked.txt" ] \
    || fail "the slot's tree is not clean after the hand-off (or its ignored build files are gone): $(git -C "$s1/vp/tree" status --porcelain | head -3)"
  # N4: the symlink in a per-run dir handed off as a link and removed; the folder it leads to untouched.
  [ "$(stat -c %a "$t/outside") $(stat -c %a "$t/outside/f")" = "555 444" ] && [ "$(cat "$t/outside/f")" = kept ] \
    && [ "$(readlink "$out/a1.scratch/gate/runs/outside-link")" = "$t/outside" ] && [ ! -e "$s1/vp/gate/runs/outside-link" ] && [ ! -L "$s1/vp/gate/runs/outside-link" ] \
    || fail "a symlink in a per-run dir: the read-only folder outside the slot changed ($(stat -c %a "$t/outside")), or the link was not handed off and removed"
  grep -q "^a1 exit 1 [0-9:]* head=$h1$" "$out/a1.gate.log" || fail "no status line"
  grep -q "^launch a1 .* pid=$(cat "$out/a1.pid") .* head=$h1 slot=1$" "$out/a1.gate.log" || fail "no launch line naming the launcher's pid and slot"
  [ ! -e "$f" ] && grep -q "deleted  $f " "$out/a1.gc.log" || fail "the run's gc did not delete the released lease"
  [ "$(grep -n '^gate pass a1 ' "$out/a1.gate.log" | cut -d: -f1)" -lt "$(grep -n '^gc: ' "$out/a1.gate.log" | cut -d: -f1)" ] || fail "gc ran before the start gate"
  [ "$(facts "$t/a1.facts" path)" = "$s1/head/tools/verify_patch.sh" ] || fail "the verify that ran is not the slot's: $(facts "$t/a1.facts" path)"
  [ "$(facts "$t/a1.facts" vpd)" = "$s1/vp" ] && [ "$(facts "$t/a1.facts" head)" = "$h1" ] || fail "the verify's VERIFY_PATCH_DIR or HEAD"
  [ "$(facts "$t/a1.facts" nice)" = 19 ] && facts "$t/a1.facts" policy | grep -q SCHED_IDLE || fail "the verify is not at nice 19, idle class"
  [ "$(facts "$t/a1.facts" stdin)" = /dev/null ] || fail "the verify's stdin is not /dev/null"
  # The verify's defaults when the caller set neither (the test's own environment has neither:
  # --check clears them): VIGIL_OPTICS_SKIP_GPU_TESTS=1 and CARGO_BUILD_JOBS=4, both in run.txt.
  [ "$(facts "$t/a1.facts" gpu_skip) $(facts "$t/a1.facts" build_jobs)" = "1 4" ] \
    && grep -qxF "env VIGIL_OPTICS_SKIP_GPU_TESTS=1 (default) CARGO_BUILD_JOBS=4 (default)" "$out/a1.run.txt" \
    || fail "a run whose caller set neither: its verify has not VIGIL_OPTICS_SKIP_GPU_TESTS=1 and CARGO_BUILD_JOBS=4, or run.txt does not say so ($(facts "$t/a1.facts" gpu_skip) $(facts "$t/a1.facts" build_jobs))"
  [ "$(facts "$t/a1.facts" sid)" = "$(facts "$t/a1.facts" pgid)" ] && [ "$(facts "$t/a1.facts" leader)" = flock ] \
    && [ "$(facts "$t/a1.facts" runlock_fds)" = 0 ] || fail "the verify has no session of its own under flock(1), or holds run.lock itself"
  local run1; run1=$(ls -d "$out"/a1.scratch/logs/*) || fail "no logs dir in the hand-off"
  [ -f "$run1/landing-tests.log" ] && [ -f "$run1/ro/f" ] && [ -f "$out/a1.scratch/gate-baseline/$h1.txt" ] && [ -f "$out/a1.scratch/gate/runs/${h1:0:7}+tree-1/summary.txt" ] \
    && [ -f "$out/a1.scratch/gate-steps/runs/${h1:0:7}+tree-1/t2-window.log" ] && [ -f "$out/a1.scratch/head-steps/$h1-0123456789ab/safety-check.status" ] \
    || fail "the hand-off lacks a log, the baseline, a gate run or head-steps"
  [ -z "$(find "$s1/vp/logs" "$s1/vp/gate/runs" "$s1/vp/gate-steps/runs" -mindepth 1)" ] && [ ! -e "$s1/vp/.stale" ] \
    || fail "the slot kept per-run dirs (a read-only one in it: chmod -R u+w before the removal)"
  [ "$(cat "$s1/vp/build/count")" = 1 ] && [ -e "$s1/vp/tree/.git" ] || fail "the slot's build or tree is not kept"
  grep -q '^step:landing-tests | ' "$out/a1.expected_failures.txt" || fail "the expected file is not the patched tree's"
  [ ! -e "$s1/run.env" ] || fail "run.env left after the hand-off"
  grep -q "^re-score: python3 -I " "$t/a1.out" || fail "no re-score command printed"
  # The re-score command as printed, --verify-log and all, scores the hand-off, though the gate step's
  # line in its tail names a path in the slot (#273); the raw verify log is refused.
  rc=0; eval "$(sed -n 's/^rescore //p' "$out/a1.run.txt")" > "$t/a1.rescore" 2>&1 || rc=$?
  [ "$rc" = 0 ] && grep -q '^expected-failures: 0 new, 2 expected still failing' "$t/a1.rescore" \
    || fail "the re-score command on the hand-off did not score it ($rc): $(cat "$t/a1.rescore")"
  local blk1="BLOCK   N-01 integrity: planted: $s1/vp/tree/web/README is planted (new)"
  grep -qxF "  FAIL  gate-integrity (log: $run1/gate-integrity.log)" "$out/a1.verify.rescore.log" \
    && grep -qxF "$blk1" "$out/a1.verify.rescore.log" && grep -qxF "$blk1" "$run1/gate-integrity.log" \
    || fail "the rescore log does not map the step lines' log paths into the hand-off, or not keep the gate lines as the step logs have them"
  rc=0; python3 -I "$HERE/landing/expected_failures.py" "$run1" --expected "$out/a1.expected_failures.txt" --verify-log "$out/a1.verify.log" > "$t/raw.rescore" 2>&1 || rc=$?
  [ "$rc" = 2 ] && grep -q 'another run' "$t/raw.rescore" || fail "the raw verify log scored against the copy: the rescore log's mapping is not tested"
  ino=$(stat -c %i "$scr/bin")

  # (b) the next run: HEAD moved on; the slot's head refreshed and cleaned, build kept, old baseline
  # dropped; a per-run dir left in the slot (no run named it) handed off apart, never as this run's.
  echo two > "$repo/web/README"; g commit -q -am two; h2=$(g rev-parse HEAD)
  touch "$s1/head/junk"
  mkdir -p "$s1/vp/logs/stray-run"; echo stray > "$s1/vp/logs/stray-run/x"
  # Its caller sets the GPU and build values: the verify has the caller's, and run.txt says so.
  rc=0; EXPECT_HEAD=$h2 VIGIL_OPTICS_SKIP_GPU_TESTS=0 CARGO_BUILD_JOBS=7 STUB_FACTS="$t/b1.facts" vs run b1 "$out" -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ "$(facts "$t/b1.facts" head)" = "$h2" ] && [ ! -e "$s1/head/junk" ] || fail "the slot's head was not refreshed to the new HEAD"
  [ "$(facts "$t/b1.facts" gpu_skip) $(facts "$t/b1.facts" build_jobs)" = "0 7" ] \
    && grep -qxF "env VIGIL_OPTICS_SKIP_GPU_TESTS=0 (the caller's) CARGO_BUILD_JOBS=7 (the caller's)" "$out/b1.run.txt" \
    || fail "a run whose caller set VIGIL_OPTICS_SKIP_GPU_TESTS=0 and CARGO_BUILD_JOBS=7: its verify has not the caller's, or run.txt does not say so ($(facts "$t/b1.facts" gpu_skip) $(facts "$t/b1.facts" build_jobs))"
  [ "$(cat "$s1/vp/build/count")" = 2 ] || fail "the slot's build was not kept between runs"
  [ ! -e "$s1/vp/gate-baseline/$h1.txt" ] && [ -f "$s1/vp/gate-baseline/$h2.txt" ] || fail "an old HEAD's baseline was kept, or this HEAD's dropped"
  [ -f "$out/b1.leftover.scratch/logs/stray-run/x" ] && [ "$(ls "$out/b1.scratch/logs" | wc -l)" = 1 ] && grep -q '^logs .*/b1.scratch/logs/' "$out/b1.run.txt" \
    || fail "a per-run dir left in the slot was handed off as the run's own"
  # Another run's rescore log (b1's, in the same slot: its gate lines a1's to the byte) is refused for a1's logs.
  rc=0; python3 -I "$HERE/landing/expected_failures.py" "$run1" --expected "$out/a1.expected_failures.txt" --verify-log "$out/b1.verify.rescore.log" > "$t/other.rescore" 2>&1 || rc=$?
  [ "$rc" = 2 ] && grep -q 'another run' "$t/other.rescore" || fail "another run's rescore log scored a1's hand-off ($rc): $(cat "$t/other.rescore")"
  grep -qxF "verify_slot: launcher $scr/bin/verify_slot.sh (started as $SELF): bin/ already HEAD $h2's" "$out/b1.gate.log" && [ "$(stat -c %i "$scr/bin")" = "$ino" ] \
    || fail "bin/ was made anew though HEAD's tools did not change"
  # (c) HEAD moved: nothing runs. (d) a run name already used: refused, and its files untouched.
  rc=0; EXPECT_HEAD=$h1 STUB_FACTS="$t/c1.facts" vs run c1 "$out" -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 3 ] && [ ! -e "$t/c1.facts" ] && [ ! -s "$out/c1.verify.log" ] && grep -q '^HEAD moved c1 ' "$out/c1.gate.log" || fail "HEAD moved: exit $rc"
  cp "$out/a1.verify.log" "$t/a1.verify.log.before"
  rc=0; vs run a1 "$out" -- "$t/p1.patch" > /dev/null 2> "$t/again.err" || rc=$?
  [ "$rc" = 2 ] && grep -q "NAME a1 was used before" "$t/again.err" && cmp -s "$out/a1.verify.log" "$t/a1.verify.log.before" \
    || fail "a used run name was not refused ($rc)"
  # (d2) a NAME used twice at once: the second is refused at once; the first goes on, its log whole.
  STUB_WAIT="$t/go-n1" STUB_FACTS="$t/n1.facts" vs run n1 "$out" -- "$t/p1.patch" > /dev/null 2>&1 &
  local pn=$!
  started "$t/go-n1" "$pn" n1
  rc=0; STUB_FACTS="$t/n1b.facts" vs run n1 "$out" -- "$t/p1.patch" > /dev/null 2> "$t/n1b.err" || rc=$?
  [ "$rc" = 2 ] && grep -q "NAME n1 was used before (or is running)" "$t/n1b.err" && [ ! -e "$t/n1b.facts" ] || fail "a NAME running was taken again ($rc)"
  touch "$t/go-n1"; rc=0; wait "$pn" || rc=$?
  [ "$rc" = 1 ] && grep -q '^verify_patch: FAIL$' "$out/n1.verify.log" && grep -q '^n1 exit 1 ' "$out/n1.gate.log" || fail "the first n1 did not finish whole ($rc)"
  # (e) two runs at once take two slots; (f) a slot whose vp/lock a verify still holds is busy.
  STUB_WAIT="$t/go-e1" STUB_FACTS="$t/e1.facts" vs run e1 "$out" -- "$t/p1.patch" > /dev/null 2>&1 &
  local pe1=$!
  started "$t/go-e1" "$pe1" e1
  STUB_WAIT="$t/go-e2" STUB_FACTS="$t/e2.facts" vs run e2 "$out" -- "$t/p1.patch" > /dev/null 2>&1 &
  local pe2=$!
  started "$t/go-e2" "$pe2" e2
  stop_here e
  [ "$(facts "$t/e1.facts" vpd)" = "$s1/vp" ] && [ "$(facts "$t/e2.facts" vpd)" = "$s2/vp" ] || fail "two runs at once did not take slots 1 and 2"
  ! flock -n "$s1/run.lock" true || fail "a running verify's slot has run.lock free"
  touch "$t/go-e1" "$t/go-e2"; wait "$pe1" "$pe2"
  setsid flock "$s1/vp/lock" sleep 60 & local holder=$!; helper "$holder"
  until ! flock -n "$s1/vp/lock" true; do sleep 0.1; done
  stop_here f
  rc=0; STUB_FACTS="$t/f1.facts" vs run f1 "$out" -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  kill -- "-$holder"; wait "$holder" 2> /dev/null; until flock -n "$s1/vp/lock" true; do sleep 0.1; done
  [ "$(facts "$t/f1.facts" vpd)" = "$s2/vp" ] || fail "a slot whose vp/lock is held was taken"
  # (g) SIGTERM to the launcher: the whole verify stops, the run is handed off, the slot is free.
  STUB_WAIT="$t/go-g1" STUB_FACTS="$t/g1.facts" vs run g1 "$out" -- "$t/p1.patch" > /dev/null 2>&1 &
  local pg=$!
  started "$t/go-g1" "$pg" g1
  kill -TERM "$(cat "$out/g1.pid")"
  rc=0; wait "$pg" || rc=$?
  [ "$rc" = 143 ] && grep -q '^g1 exit 143 ' "$out/g1.gate.log" || fail "SIGTERM: exit $rc"
  ! kill -0 "$(facts "$t/g1.facts" pid)" 2>/dev/null || fail "SIGTERM left the verify running"
  sg=$(dirname "$(facts "$t/g1.facts" vpd)"); flock -n "$sg/lock" true && flock -n "$sg/run.lock" true && [ -d "$out/g1.scratch" ] && [ ! -e "$sg/run.env" ] \
    || fail "SIGTERM: the slot is not free, or the run not handed off"
  # (h) a launcher killed with SIGKILL: its verify, an orphan, keeps run.lock, so the slot stays busy
  # (a run meanwhile takes another; status says busy); once it ends, the slot's next run hands its
  # run off into its OUTDIR first.
  STUB_WAIT="$t/go-k1" STUB_FACTS="$t/k1.facts" vs run k1 "$out" -- "$t/p1.patch" > /dev/null 2>&1 &
  local pk=$!
  started "$t/go-k1" "$pk" k1
  kill -KILL "$(cat "$out/k1.pid")"; wait "$pk" 2> /dev/null
  [ "$(dirname "$(facts "$t/k1.facts" vpd)")" = "$s1" ] && flock -n "$s1/lock" true || fail "SIGKILL: the launcher's slot lock is not free"
  ! flock -n "$s1/run.lock" true || fail "SIGKILL: the orphan verify does not hold run.lock"
  stop_here h
  vs status > "$t/status-k.out" 2>&1 && grep -q '^slot 1: busy' "$t/status-k.out" || fail "status: an orphan's slot is not busy: $(cat "$t/status-k.out")"
  rc=0; STUB_FACTS="$t/k1b.facts" vs run k1b "$out" -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$(facts "$t/k1b.facts" vpd)" = "$s2/vp" ] || fail "a run took the slot an orphan verify still runs in"
  touch "$t/go-k1"
  while kill -0 "$(facts "$t/k1.facts" pid)" 2>/dev/null; do sleep 0.1; done
  until flock -n "$s1/run.lock" true; do sleep 0.1; done
  [ -f "$s1/run.env" ] || fail "SIGKILL left no run.env"
  rc=0; STUB_FACTS="$t/k2.facts" vs run k2 "$out" --slot 1 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  ls "$out"/k1.scratch/logs/* > /dev/null 2>&1 && grep -q "handed off k1's run" "$out/k2.gate.log" \
    && [ "$(ls "$out"/k2.scratch/logs | wc -l)" = 1 ] || fail "the killed launcher's run was not handed off by the next"
  cmp -s "$out/k1.patch" "$t/p1.patch" && grep -qxF "patch $(sha256sum < "$t/p1.patch" | cut -d' ' -f1) $t/p1.patch -> $out/k1.patch" "$out/k1.run.txt" \
    && grep -q "^handed off by k2 (slot 1) " "$out/k1.run.txt" || fail "the killed launcher's patch was not frozen into its OUTDIR, its sha256 in its run.txt"
  # (i) HEAD moving during a run: the status line names the HEAD verified, and the new one apart.
  STUB_WAIT="$t/go-m1" STUB_FACTS="$t/m1.facts" vs run m1 "$out" -- "$t/p1.patch" > /dev/null 2>&1 &
  local pm=$!
  started "$t/go-m1" "$pm" m1
  echo three > "$repo/web/README"; g commit -q -am three; h3=$(g rev-parse HEAD)
  touch "$t/go-m1"; wait "$pm"
  grep -q "^m1 exit 1 [0-9:]* head=$h2 root-head=$h3 (HEAD moved during the run)$" "$out/m1.gate.log" \
    && grep -q "^head $h2$" "$out/m1.run.txt" || fail "HEAD moved during a run: the status line does not name the HEAD verified: $(tail -1 "$out/m1.gate.log")"
  # (j) a stale index.lock in a slot's head: removed (nothing uses the slot), the run goes on there.
  f=$(git -C "$s1/head" rev-parse --path-format=absolute --git-path index.lock); : > "$f"
  rc=0; STUB_FACTS="$t/j1.facts" vs run j1 "$out" --slot 1 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ ! -e "$f" ] && grep -q "^removed a stale $f (slot 1, nothing uses it)$" "$out/j1.gate.log" \
    && [ "$(facts "$t/j1.facts" head)" = "$h3" ] || fail "a stale index.lock wedged slot 1 ($rc)"
  # (k) a stale index.lock while a process uses the slot: left; the slot marked broken; --slot 1
  # gives up (exit 2), a run without --slot takes slot 2; once nothing uses it, the next run there
  # rebuilds it, its build kept.
  n=$(cat "$s1/vp/build/count")
  (cd "$s1/head" && exec sleep 120) > /dev/null 2>&1 < /dev/null & local user=$!; helper "$user"
  : > "$f"
  rc=0; STUB_FACTS="$t/k3.facts" vs run k3 "$out" --slot 1 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 2 ] && [ -e "$f" ] && [ ! -e "$t/k3.facts" ] && grep -q "^slot 1 could not be made ready: in use" "$out/k3.gate.log" \
    && grep -q "^k3 exit 2 .* head=none (not launched" "$out/k3.gate.log" && [ -n "$(sc lease show verify/slot-1 --field broken)" ] \
    || fail "a slot in use with a stale index.lock: exit $rc"
  rc=0; STUB_FACTS="$t/k4.facts" vs run k4 "$out" -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ "$(facts "$t/k4.facts" vpd)" = "$s2/vp" ] || fail "a run did not go on to slot 2 when slot 1 could not be made ready ($rc)"
  kill "$user"; wait "$user" 2> /dev/null
  rc=0; STUB_FACTS="$t/k5.facts" vs run k5 "$out" --slot 1 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ ! -e "$f" ] && grep -q "^slot 1 rebuilt (it was marked broken: " "$out/k5.gate.log" && [ -z "$(sc lease show verify/slot-1 --field broken)" ] \
    && [ "$(cat "$s1/vp/build/count")" = $((n + 1)) ] && [ "$(facts "$t/k5.facts" vpd)" = "$s1/vp" ] || fail "the broken slot 1 was not rebuilt with its build ($rc)"
  # (l) a slot whose head is broken (its .git file garbage): refresh fails, marked broken; the next
  # run there links it back to its registration, adds head.new, swaps the two, repairs both and
  # removes the old: one registration of slot-2/head, none of head.new.
  echo "gitdir: /nowhere" > "$s2/head/.git"
  rc=0; vs run l1 "$out" --slot 2 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 2 ] && [ -n "$(sc lease show verify/slot-2 --field broken)" ] || fail "a slot with a broken head was not marked broken ($rc)"
  rc=0; STUB_FACTS="$t/l2.facts" vs run l2 "$out" --slot 2 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ "$(git -C "$s2/head" rev-parse HEAD)" = "$h3" ] && grep -q "^slot 2 rebuilt" "$out/l2.gate.log" || fail "the broken head of slot 2 was not rebuilt ($rc)"
  [ "$(g worktree list --porcelain | grep -cxF "worktree $s2/head")" = 1 ] && ! g worktree list --porcelain | grep -qxF "worktree $s2/head.new" \
    && [ ! -e "$s2/head.new" ] && [ "$(git -C "$s2/head" rev-parse --show-toplevel)" = "$s2/head" ] \
    || fail "the rebuilt head of slot 2 is not registered once, or head.new is left: $(g worktree list --porcelain | grep "^worktree $s2/")"
  # (m) a retired slot (released with --retire-slot; a plain release is refused) is not used; (n) a
  # slot whose lease record is gone is made whole and used.
  rc=0; sc lease release verify/slot-3 > /dev/null || rc=$?
  [ "$rc" = 2 ] || fail "a slot's lease was released without --retire-slot"
  sc lease new --owner verify --id slot-3 --permanent --exist-ok --purpose "verify slot 3 (tools/verify_slot.sh)" > /dev/null || fail "slot 3"
  sc lease release verify/slot-3 --retire-slot > /dev/null || fail "--retire-slot"
  rc=0; STUB_FACTS="$t/m1r.facts" vs run m1r "$out" --slot 3 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 2 ] && [ ! -e "$t/m1r.facts" ] && grep -q "slot 3 cannot be used" "$out/m1r.gate.log" || fail "a retired slot was used ($rc)"
  rm -f -- "$scr/.leases/verify/slot-2.json"
  rc=0; STUB_FACTS="$t/n2.facts" vs run n2 "$out" --slot 2 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ "$(facts "$t/n2.facts" vpd)" = "$s2/vp" ] && grep -q "record made again" "$out/n2.gate.log" \
    && [ -f "$scr/.leases/verify/slot-2.json" ] || fail "a slot whose record was gone was not made whole ($rc)"
  # (n2) A2: a head registered but no worktree there: its .git gone and its HEAD a commit on no ref,
  # so gc's prune keeps its registration, a line the gate log says. Its refresh fails (marked
  # broken); the next run there leaves it before head.new is added (WHY), the head as it was; once
  # its .git is back, the run after rebuilds it, registered once; its gc's prune is skipped (its lock
  # file a symlink: never opened), a line the gate log says too.
  git -C "$s2/head" -c user.name=verify_slot -c user.email=verify_slot@localhost commit -q --allow-empty -m "n2: on no ref" || fail "(n2) commit"
  cp "$s2/head/.git" "$t/n2.git" && rm -f -- "$s2/head/.git" || fail "(n2) its .git"
  rc=0; vs run n2a "$out" --slot 2 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 2 ] && [ -n "$(sc lease show verify/slot-2 --field broken)" ] \
    && grep '^git worktree prune' "$out/n2a.gate.log" | grep -F "prunable kept, locked around the prune" | grep -qF "$s2/head: its HEAD " \
    || fail "(n2) a head registered without its .git was not marked broken, or gc's prune line was not said ($rc)"
  rc=0; vs run n2b "$out" --slot 2 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 2 ] && grep -qF "slot 2 could not be made ready: $s2/head is registered, but is no worktree there" "$out/n2b.gate.log" \
    && [ ! -e "$s2/head.new" ] && [ ! -e "$s2/head/.git" ] && [ -e "$s2/head/tools/verify_slot.sh" ] \
    && [ "$(g worktree list --porcelain | grep -cxF "worktree $s2/head")" = 1 ] \
    || fail "(n2) a head registered but no worktree there was rebuilt over, or not left before head.new was added ($rc)"
  cp "$t/n2.git" "$s2/head/.git"
  ln -sfn "$t/n2-elsewhere" "$repo/.git/scratch-prune.lock"
  rc=0; STUB_FACTS="$t/n2c.facts" vs run n2c "$out" --slot 2 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  rm -f -- "$repo/.git/scratch-prune.lock"
  [ "$rc" = 1 ] && grep -q "^slot 2 rebuilt" "$out/n2c.gate.log" && [ "$(g worktree list --porcelain | grep -cxF "worktree $s2/head")" = 1 ] \
    && grep -qF "git worktree prune skipped: cannot open $repo/.git/scratch-prune.lock: " "$out/n2c.gate.log" && [ ! -e "$t/n2-elsewhere" ] \
    || fail "(n2) once its .git was back, slot 2 was not rebuilt, registered once, or its skipped prune not said ($rc)"
  # (p) Finding 11: launchers at once, one started as bin/'s copy (in slot 2), one as slot 1's head's
  # copy, HEAD's (re-executed from bin/; in slot 3, made anew after its retirement), and a stale
  # index.lock in slot 1's head. Neither is a user of slot 1: in-use sees none there, and each one's
  # script is bin/'s, none of its fds in slot 1. A third, also started as slot 1's head's copy,
  # removes the stale lock and runs in slot 1, which is not marked broken.
  STUB_WAIT="$t/go-w1" STUB_FACTS="$t/w1.facts" vsb run w1 "$out" --slot 2 -- "$t/p1.patch" > /dev/null 2>&1 &
  local pw=$! pw0
  started "$t/go-w1" "$pw" w1
  STUB_WAIT="$t/go-w0" STUB_FACTS="$t/w0.facts" vsh run w0 "$out" --slot 3 -- "$t/p1.patch" > /dev/null 2>&1 &
  pw0=$!
  started "$t/go-w0" "$pw0" w0
  f=$(git -C "$s1/head" rev-parse --path-format=absolute --git-path index.lock); : > "$f"
  rc=0; sc in-use "$s1/head" "$s1/vp" > "$t/w-inuse.out" || rc=$?
  [ "$rc" = 0 ] && fds "$(cat "$out/w1.pid")" | grep -qxF "$scr/bin/verify_slot.sh" && fds "$(cat "$out/w0.pid")" | grep -qxF "$scr/bin/verify_slot.sh" \
    && ! fds "$(cat "$out/w1.pid")" | grep -qF "$s1/" && ! fds "$(cat "$out/w0.pid")" | grep -qF "$s1/" \
    || fail "a launcher (started as bin/'s copy, or as slot 1's) is a user of slot 1, or does not run bin/'s copy ($rc): $(cat "$t/w-inuse.out")"
  rc=0; STUB_FACTS="$t/w2.facts" vsh run w2 "$out" --slot 1 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ ! -e "$f" ] && grep -qxF "removed a stale $f (slot 1, nothing uses it)" "$out/w2.gate.log" && [ "$(facts "$t/w2.facts" vpd)" = "$s1/vp" ] \
    && [ -z "$(sc lease show verify/slot-1 --field broken)" ] || fail "launchers at once and a stale index.lock in slot 1: slot 1 not used, or marked broken ($rc)"
  touch "$t/go-w1" "$t/go-w0"; rc=0; wait "$pw" || rc=$?; wait "$pw0" || rc=$((rc + 10 * $?))
  [ "$rc" = 11 ] && [ "$(facts "$t/w1.facts" vpd)" = "$s2/vp" ] && [ "$(facts "$t/w0.facts" vpd)" = "$scr/verify/slot-3/vp" ] \
    || fail "the launchers in slots 2 and 3 did not run there (exit $rc: 1 + 10 x 1 expected)"
  # (q) Finding 13: a run may be live in slot 1 (its run.env names a live verify; then its run.lock
  # held): the slot is busy (a run takes slot 2), and sweep_slot, handoff and drop_old_caches leave
  # its per-run dirs, old caches, tree and run.env as they are; once it ends, the next run there
  # hands it off into its OUTDIR.
  sleep 300 > /dev/null 2>&1 < /dev/null & local ghost=$!; helper "$ghost"
  printf 'OLD_NAME=ghost\nOLD_OUT=%q\nOLD_SHA=%q\nOLD_PID=999999999\nOLD_START=1\nOLD_VPID=%q\nOLD_VSTART=%q\n' "$out" "$h3" "$ghost" "$(pstart "$ghost")" > "$s1/run.env"
  mkdir -p "$s1/vp/logs/ghost-run"; echo live > "$s1/vp/logs/ghost-run/x"; echo old > "$s1/vp/gate-baseline/0000000000000000000000000000000000000000.txt"
  echo live > "$s1/vp/tree/live.txt"
  live_kept() { [ -f "$s1/vp/logs/ghost-run/x" ] && [ -f "$s1/vp/gate-baseline/0000000000000000000000000000000000000000.txt" ] && [ -f "$s1/vp/tree/live.txt" ] \
    && grep -q '^OLD_NAME=ghost$' "$s1/run.env" && [ ! -e "$out/ghost.scratch" ]; }
  rc=0; STUB_FACTS="$t/q1.facts" vs run q1 "$out" -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ "$(facts "$t/q1.facts" vpd)" = "$s2/vp" ] && live_kept || fail "a run took slot 1, whose run.env names a live verify ($rc)"
  (SLOT="$s1" K=1 NAME=qu OUT="$out" G="$t/q.log"; sweep_slot; handoff ghost "$out" "$h3" "$t/q.log"; drop_old_caches "$h3") > /dev/null
  live_kept && [ "$(grep -c "run.env's verify of ghost, pid $ghost, is alive" "$t/q.log")" = 3 ] \
    || fail "sweep_slot, handoff or drop_old_caches touched slot 1 while its run.env names a live verify: $(cat "$t/q.log")"
  kill "$ghost"; wait "$ghost" 2> /dev/null
  setsid flock "$s1/run.lock" sleep 60 > /dev/null 2>&1 < /dev/null & local holder=$!; helper "$holder"
  until ! flock -n "$s1/run.lock" true; do sleep 0.1; done
  (SLOT="$s1" K=1 NAME=qu OUT="$out" G="$t/q2.log"; sweep_slot; handoff ghost "$out" "$h3" "$t/q2.log"; drop_old_caches "$h3") > /dev/null
  live_kept && [ "$(grep -c "its run.lock is held" "$t/q2.log")" = 3 ] || fail "sweep_slot, handoff or drop_old_caches touched slot 1 while its run.lock is held: $(cat "$t/q2.log")"
  kill -- "-$holder"; wait "$holder" 2> /dev/null; until flock -n "$s1/run.lock" true; do sleep 0.1; done
  rc=0; STUB_FACTS="$t/q3.facts" vs run q3 "$out" --slot 1 -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ -f "$out/ghost.scratch/logs/ghost-run/x" ] && grep -q "handed off ghost's run" "$out/q3.gate.log" && [ ! -e "$s1/vp/tree/live.txt" ] \
    && [ ! -e "$s1/vp/gate-baseline/0000000000000000000000000000000000000000.txt" ] && [ ! -e "$s1/run.env" ] || fail "the run once live in slot 1 was not handed off after it ended ($rc)"
  # (r) bin/ made HEAD's again when HEAD's launcher changes. A launcher running the old copy goes on:
  # its script and its scratch.py (fd 5) are the old copy's, removed, and still run. Two launchers at
  # once (gated) make bin/ HEAD's once (.bin.lock), swap it in whole and leave no .bin.new. A launcher
  # started as bin/'s copy, current, neither refreshes nor re-executes.
  STUB_WAIT="$t/go-r0" STUB_FACTS="$t/r0.facts" vs run r0 "$out" -- "$t/p1.patch" > /dev/null 2>&1 &
  local pr=$! pr1 pr2
  started "$t/go-r0" "$pr" r0
  ino=$(stat -c %i "$scr/bin")
  echo "# (r): HEAD's launcher, changed" >> "$repo/tools/verify_slot.sh"; g commit -q -am four; h4=$(g rev-parse HEAD)
  vs gated r1 "$out" -- true > /dev/null 2>&1 & pr1=$!
  vs gated r2 "$out" -- true > /dev/null 2>&1 & pr2=$!
  rc=0; wait "$pr1" || rc=$?; wait "$pr2" || rc=$?
  [ "$rc" = 0 ] && cmp -s "$scr/bin/verify_slot.sh" "$repo/tools/verify_slot.sh" && [ "$(stat -c %i "$scr/bin")" != "$ino" ] \
    && [ -z "$(find "$scr" -maxdepth 1 -name '.bin.new.*')" ] && [ "$(stat -c %a "$scr/bin/verify_slot.sh")" = 444 ] \
    && [ "$(cat "$out/r1.gate.log" "$out/r2.gate.log" | grep -cxF "verify_slot: launcher $scr/bin/verify_slot.sh (started as $SELF): bin/ refreshed from HEAD $h4")" = 1 ] \
    && [ "$(cat "$out/r1.gate.log" "$out/r2.gate.log" | grep -cxF "verify_slot: launcher $scr/bin/verify_slot.sh (started as $SELF): bin/ already HEAD $h4's")" = 1 ] \
    || fail "two launchers at once did not make bin/ HEAD's once ($rc)"
  rc=0; python3 -I "/proc/$(cat "$out/r0.pid")/fd/5" --root "$scr" --repo "$repo" status --no-size > /dev/null 2>&1 || rc=$?
  [ "$rc" = 0 ] && fds "$(cat "$out/r0.pid")" | grep -q "^$scr/\.bin\.new\.[0-9]*/scratch\.py (deleted)$" \
    && fds "$(cat "$out/r0.pid")" | grep -q "^$scr/\.bin\.new\.[0-9]*/verify_slot\.sh (deleted)$" \
    || fail "the old launcher's script and scratch.py are not its old copy's, removed, or that scratch.py no longer runs ($rc): $(fds "$(cat "$out/r0.pid")")"
  touch "$t/go-r0"; rc=0; wait "$pr" || rc=$?
  [ "$rc" = 1 ] && grep -q '^r0 exit 1 ' "$out/r0.gate.log" || fail "a launcher running the old bin/ did not finish ($rc)"
  ino=$(stat -c %i "$scr/bin")
  rc=0; STUB_FACTS="$t/r3.facts" vsb run r3 "$out" -- "$t/p1.patch" > /dev/null 2>&1 || rc=$?
  [ "$rc" = 1 ] && [ "$(stat -c %i "$scr/bin")" = "$ino" ] && grep -qxF "verify_slot: launcher $scr/bin/verify_slot.sh: bin/ already HEAD $h4's" "$out/r3.gate.log" \
    || fail "a launcher started as bin/'s current copy refreshed or re-executed ($rc)"
  # (s) N2, several patches: frozen as NAME.1.patch, NAME.2.patch in the order given, each one's
  # sha256 in run.txt; the file the second made is gone from the slot's tree after the hand-off.
  rc=0; STUB_FACTS="$t/mp.facts" vs run mp "$out" -- "$t/p1.patch" "$t/p2.patch" > /dev/null 2>&1 || rc=$?
  sg=$(dirname "$(facts "$t/mp.facts" vpd)")
  [ "$rc" = 1 ] && cmp -s "$out/mp.1.patch" "$t/p1.patch" && cmp -s "$out/mp.2.patch" "$t/p2.patch" && [ ! -e "$out/mp.patch" ] \
    && [ "$(stat -c %a "$out/mp.1.patch") $(stat -c %a "$out/mp.2.patch")" = "444 444" ] \
    && grep -qxF "patch $(sha256sum < "$t/p1.patch" | cut -d' ' -f1) $t/p1.patch -> $out/mp.1.patch" "$out/mp.run.txt" \
    && grep -qxF "patch $(sha256sum < "$t/p2.patch" | cut -d' ' -f1) $t/p2.patch -> $out/mp.2.patch" "$out/mp.run.txt" \
    && [ ! -e "$sg/vp/tree/web/NEW" ] && [ -z "$(git -C "$sg/vp/tree" status --porcelain)" ] \
    || fail "two patches: not frozen as mp.1.patch and mp.2.patch with their sha256, or the tree not clean ($rc)"
  # (o) gated: any CMD, its exit status, the lines; HEAD moved. CMD has the GPU and build defaults
  # (ok: the caller set neither), or the caller's value (okc: the GPU one alone), and run.txt says so.
  rc=0; EXPECT_HEAD=$h4 vs gated ok "$out" -- sh -c 'echo ran; echo "env $VIGIL_OPTICS_SKIP_GPU_TESTS $CARGO_BUILD_JOBS"; exit 7' > /dev/null 2>&1 || rc=$?
  [ "$rc" = 7 ] && grep -q '^ran$' "$out/ok.verify.log" && grep -q "^ok exit 7 .* head=$h4$" "$out/ok.gate.log" \
    && grep -q "^launch ok .* pid=$(cat "$out/ok.pid") " "$out/ok.gate.log" && grep -q '^exit 7$' "$out/ok.run.txt" || fail "gated: exit $rc"
  grep -qxF 'env 1 4' "$out/ok.verify.log" && grep -qxF "env VIGIL_OPTICS_SKIP_GPU_TESTS=1 (default) CARGO_BUILD_JOBS=4 (default)" "$out/ok.run.txt" \
    || fail "gated, its caller setting neither: CMD has not VIGIL_OPTICS_SKIP_GPU_TESTS=1 and CARGO_BUILD_JOBS=4, or run.txt does not say so: $(grep '^env ' "$out/ok.verify.log")"
  rc=0; VIGIL_OPTICS_SKIP_GPU_TESTS=0 vs gated okc "$out" -- sh -c 'echo "env $VIGIL_OPTICS_SKIP_GPU_TESTS $CARGO_BUILD_JOBS"' > /dev/null 2>&1 || rc=$?
  [ "$rc" = 0 ] && grep -qxF 'env 0 4' "$out/okc.verify.log" \
    && grep -qxF "env VIGIL_OPTICS_SKIP_GPU_TESTS=0 (the caller's) CARGO_BUILD_JOBS=4 (default)" "$out/okc.run.txt" \
    || fail "gated, its caller setting VIGIL_OPTICS_SKIP_GPU_TESTS=0 alone: CMD has not 0 and 4, or run.txt does not say so ($rc): $(grep '^env ' "$out/okc.verify.log")"
  rc=0; EXPECT_HEAD=0000000000000000000000000000000000000000 vs gated moved "$out" -- sh -c 'echo should-not-run' > /dev/null 2>&1 || rc=$?
  [ "$rc" = 3 ] && [ ! -s "$out/moved.verify.log" ] && grep -q '^HEAD moved moved ' "$out/moved.gate.log" || fail "gated: HEAD moved: exit $rc"
  vs status > "$t/status.out" 2>&1 && grep -q '^slot 1: free, head ' "$t/status.out" && grep -qxF "launcher: $scr/bin/verify_slot.sh, HEAD's" "$t/status.out" \
    || fail "status: $(cat "$t/status.out")"
  # Everything this test made is its own: its scratch root's slots are leases of its repository.
  for d in "$scr"/verify/slot-[12]/head "$scr"/verify/slot-[12]/vp/tree; do
    [ "$(git -C "$d" rev-parse --path-format=absolute --git-common-dir)" = "$repo/.git" ] || fail "$d is not the test repository's"
  done
  # (u) N2: slot 2, which ran verifies (and whose head was rebuilt), retired: scratch.py gc deletes it
  # (its tree clean, nothing in use) and prunes its worktrees' registrations.
  sc lease release verify/slot-2 --retire-slot > /dev/null || fail "--retire-slot slot 2"
  rc=0; PATH="$t/bin:$PATH" python3 -I "$HERE/scratch.py" --root "$scr" --repo "$repo" gc > "$t/u.gc.out" 2>&1 || rc=$?
  [ "$rc" = 0 ] && [ ! -e "$s2" ] && grep -q "deleted  $s2 " "$t/u.gc.out" && ! g worktree list --porcelain | grep -qF "worktree $s2/" \
    || fail "slot 2, retired after its verifies, was not deleted by gc, or its worktrees not pruned ($rc): $(grep -F "$s2" "$t/u.gc.out" | head -3)"
  # (w) reap signals only what is the test's own, exactly. A job of this shell whose recorded start
  # time is not its own is left, as a helper and as a launcher. A stub's group is signalled only
  # when its pgid is its sid and not the test's own group; else the stub alone. (Stand-ins: sleep
  # jobs, and a group of three sleeps led by one, made with setsid; its wait for the group ends when
  # its leader is gone, and after 30 s by the clock.)
  local wj1 wj2 wg ws w1 w2 end
  sleep 60 > /dev/null 2>&1 < /dev/null & wj1=$!; helper "$wj1"
  sleep 60 > /dev/null 2>&1 < /dev/null & wj2=$!; helper "$wj2"
  echo "$wj1 1" > "$t/w.helpers"; kill_helpers " $wj1 " "$t/w.helpers"
  echo "$wj2" > "$t/w.launcher-pid"; echo "$wj2 1" > "$t/w.launchers"; REAPED=" "
  kill_launchers " $wj2 " "$t/w.launchers" "$t/w.launcher-pid"
  setsid bash -c 'sleep 60 & echo $! > "$0.1"; sleep 60 & echo $! > "$0.2"; exec sleep 60' "$t/w.group" > /dev/null 2>&1 < /dev/null &
  wg=$!; helper "$wg"; ws=$(pstart "$wg")
  end=$((SECONDS + 30))
  until [ -s "$t/w.group.1" ] && [ -s "$t/w.group.2" ] || ! kill -0 "$wg" 2> /dev/null || [ "$SECONDS" -ge "$end" ]; do sleep 0.1; done
  w1=$(cat "$t/w.group.1" 2> /dev/null); w2=$(cat "$t/w.group.2" 2> /dev/null)
  [ "$(pgid_of "$wg")" = "$wg" ] && [ "$(pgid_of "$w1")" = "$wg" ] && [ "$(pgid_of "$w2")" = "$wg" ] || fail "(w) the stand-in group is not one"
  printf 'pid=%s\nstart=%s\npgid=%s\nsid=%s\n' "$w1" "$(pstart "$w1")" "$wg" 1 > "$t/w.stub1"
  printf 'pid=%s\nstart=%s\npgid=%s\nsid=%s\n' "$w2" "$(pstart "$w2")" "$wg" "$wg" > "$t/w.stub2"
  kill_stubs "$(pgid_of $$)" "$t/w.stub1"   # its pgid is not its sid
  kill_stubs "$wg" "$t/w.stub2"             # its group stands for the test's own
  sleep 0.5
  alive "$wj1" "$(sed -n "s/^$wj1 //p" "$t/helpers" | tail -1)" || fail "(w) reap signalled a helper whose recorded start time is not its own"
  alive "$wj2" "$(sed -n "s/^$wj2 //p" "$t/helpers" | tail -1)" || fail "(w) reap signalled a launcher whose recorded start time is not its own"
  ! alive "$w1" "$(facts "$t/w.stub1" start)" && ! alive "$w2" "$(facts "$t/w.stub2" start)" && alive "$wg" "$ws" \
    || fail "(w) a stub's group was signalled though its pgid is not its sid, or is the test's own (or the stub was not)"
  kill "$wj1" "$wj2"; kill -- "-$wg"; wait "$wj1" "$wj2" "$wg" 2> /dev/null
  # (x) #270: the test is hermetic. Run again here under a caller's environment that would steer its
  # runs elsewhere, were any of it passed on: EXPECT_HEAD a wrong sha (a run without one of its own
  # stops, "HEAD moved": n1's verify never starts), the start gate's knobs at values that refuse (no
  # filesystem has 10^9 MiB free, no mean is below 0), no slots (VERIFY_SLOTS=0: "no usable slot"),
  # gc stopped at once, VIGIL_ROOT at a folder that is no checkout's top (tools/scratch.py takes it
  # over --repo), the scratch root, a re-execution's ROOT and the verify's VERIFY_PATCH_DIR there
  # too, the old stop variables at (e), the GPU and build values other than the defaults (a1 checks
  # those), the stub's facts and outside link there, and its wait file one that is there already (a
  # stub that sees it marks it, x-go.started, and goes on). It passes up to here (--stop pass-x)
  # within 600 s, its fixtures removed, and nothing is made where that environment points.
  stop_here x
  local px nx
  mkdir "$t/v-x" "$t/x-elsewhere"; : > "$t/x-go"
  env EXPECT_HEAD=0000000000000000000000000000000000000000 GATED_SAMPLES=1 GATED_INTERVAL=0 GATED_DISK_FLOOR=999999999 GATED_MEAN_BELOW=0 \
    VERIFY_SLOTS=0 VERIFY_SLOT_GC_SECONDS=0 VERIFY_SLOT_CHECK_STOP=fail-e VERIFY_SLOT_CHECK_PARENT="1 1" \
    VIGIL_OPTICS_SKIP_GPU_TESTS=0 CARGO_BUILD_JOBS=99 \
    VERIFY_SLOT_REEXEC=1 VERIFY_SLOT_ROOT="$t/x-elsewhere" VERIFY_SLOT_SCR="$t/x-elsewhere/scratch" \
    VIGIL_ROOT="$t/x-elsewhere" VIGIL_SCRATCH_ROOT="$t/x-elsewhere/scratch" VERIFY_PATCH_DIR="$t/x-elsewhere/vp" \
    STUB_FACTS="$t/x-elsewhere/facts" STUB_WAIT="$t/x-go" STUB_OUTSIDE="$t/x-elsewhere" TMPDIR="$t/v-x" \
    bash "$SELF" --check --stop pass-x > "$t/v-x.out" 2>&1 & px=$!; helper "$px"
  end=$((SECONDS + 600)); while kill -0 "$px" 2> /dev/null && [ "$SECONDS" -lt "$end" ]; do sleep 0.1; done
  ! kill -0 "$px" 2> /dev/null || kill -TERM "$px"
  rc=0; wait "$px" 2> /dev/null || rc=$?
  nx=$(find "$t/v-x" -mindepth 1 -maxdepth 1 -name 'verify_slot_check.*')
  [ "$rc" = 0 ] && [ "$(tail -1 "$t/v-x.out")" = "verify_slot self-test: OK (to (x), as --stop asks)" ] && [ -z "$nx" ] \
    && [ -z "$(ls -A "$t/x-elsewhere")" ] && [ ! -e "$t/x-go.started" ] \
    || fail "(x) the self-test under a caller's EXPECT_HEAD, GATED_*, VERIFY_SLOT*, VIGIL_*, VERIFY_PATCH_DIR, CARGO_BUILD_JOBS and STUB_* (exit $rc) did not pass, left its fixtures, or made something where they point: $(ls -A "$t/x-elsewhere" | head -3) ($(tail -2 "$t/v-x.out"))"
  # (v) The test leaves nothing running, however it ends (the r3 and r4 runs of the
  # VS-F11-slot-start mutant, which fail (p), left its two launchers, their flocks and their stub
  # verifies waiting for good). Run again here, it stops on purpose: with a fail() while two
  # verifies wait in slots 1 and 2 (e), with SIGTERM there, with a fail() while its lock holder's
  # flock holds slot 1's vp/lock (f), and with a fail() while the orphan verify of (h) waits, its
  # launcher killed. Each time, once it has exited, no process it started is alive (ps -p): its
  # stub verifies, their sessions' flocks, its launchers and its lock holders, every pid in its
  # facts, NAME.pid and helpers files; nor did its trap find any still alive 30 s after its
  # SIGTERM. With SIGKILL at (e) (no trap runs), its stub verifies end by themselves and their
  # launchers with them, within 30 s. And with SIGKILL, pid alone, to the test that started it (a
  # stand-in, while it waits at (e)): it sees that test gone (--parent), fails,
  # and ends by itself within 60 s, its trap having reaped what it started. Whatever is found alive
  # is then let go through its STUB_WAIT file, so that not even a failing run of (v) leaves a
  # verify waiting.
  local how pv nt left want end f np ns
  for how in fail-e term-e kill-e fail-f fail-h orphan-e; do
    mkdir "$t/v-$how"
    case "$how" in fail-*) f=$how ;; *) f=wait-${how#*-} ;; esac
    if [ "$how" = orphan-e ]; then   # the stand-in: it starts the run and waits, until its SIGKILL
      ( me=$BASHPID; TMPDIR="$t/v-$how" bash "$SELF" --check --stop "$f" --parent "$me $(pstart "$me")" > "$t/v-$how.out" 2>&1 &
        np=$!; echo "$np $(pstart "$np")" > "$t/v-$how.run"; wait ) & pv=$!; helper "$pv"
    else
      TMPDIR="$t/v-$how" bash "$SELF" --check --stop "$f" --parent "$$ $(pstart $$)" > "$t/v-$how.out" 2>&1 & pv=$!; helper "$pv"
    fi
    if [ "$f" != "$how" ]; then
      until [ -n "$(find "$t/v-$how" -mindepth 2 -maxdepth 2 -name stopped)" ] || ! kill -0 "$pv" 2> /dev/null; do sleep 0.1; done
      case "$how" in kill-e|orphan-e) kill -KILL "$pv" ;; *) kill -TERM "$pv" ;; esac
    fi
    rc=0; wait "$pv" 2> /dev/null || rc=$?   # (no "Killed" line from bash for kill-e)
    if [ "$how" = orphan-e ]; then   # the run, no child of this test: exit 1 here once it ended by itself, so
      rc=gone-not; read -r np ns < "$t/v-$how.run" || true
      end=$((SECONDS + 60)); while alive "$np" "$ns" && [ "$SECONDS" -lt "$end" ]; do sleep 0.1; done
      ! alive "$np" "$ns" && grep -qF "stopped at (e): the test that started this one is gone" "$t/v-$how.out" && rc=1
    fi
    nt=$(find "$t/v-$how" -mindepth 1 -maxdepth 1 -name 'verify_slot_check.*')
    left=$(survivors "$nt")
    end=$((SECONDS + 30)); while [ "$how" = kill-e ] && [ -n "$left" ] && [ "$SECONDS" -lt "$end" ]; do sleep 0.1; left=$(survivors "$nt"); done
    for f in "$nt"/go-*.started; do [ ! -e "$f" ] || : > "${f%.started}"; done
    case "$how" in term-*) want=143 ;; kill-*) want=137 ;; *) want=1 ;; esac
    [ "$rc" = "$want" ] && [ -n "$nt" ] && [ -z "$left" ] && ! grep -qF "has not ended 30 s after SIGTERM" "$t/v-$how.out" \
      && { [ "${how%-*}" != fail ] || grep -qF "stopped at (${how#fail-}) as --stop asks" "$t/v-$how.out"; } \
      || fail "(v) the self-test stopped by $how (exit $rc, $want expected) left what it started running: ${left:-none} ($(tail -2 "$t/v-$how.out"))"
  done
  # And this run's own: once its trap has reaped, nothing it started is alive (ps -p).
  finish ""
}

main() {
  case "${1:-}" in
    --check) shift; self_test "$@" ;;
    run) shift; choose_root; tmpdir_guard; from_bin run "$@"; run_verify "$@" ;;
    gated) shift; choose_root; from_bin gated "$@"; run_gated "$@" ;;
    status) choose_root; show_status ;;
    -h|--help|"") awk 'NR > 1 && !/^#/ {exit} NR > 1' "$0" ;;
    *) die "unknown command $1 (see --help)" ;;
  esac
}
main "$@"; exit $?
