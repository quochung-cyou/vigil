#!/usr/bin/env bash
# Verify one patch on its own, on top of the last commit, while other
# unfinished edits sit in the shared working tree.
#
# Exports HEAD into a fixed scratch tree (so cargo's incremental build cache
# stays valid between runs), applies the patch(es), then runs:
#   cargo check --workspace --all-targets, cargo test --release --no-fail-fast (all, or --test-pkg list),
#   the generated contract files against a fresh export (tools/contract/ts_sync.py), and the gate's
#   fixtures-tests, robot-files-strays (on the patched tree's index), robot-files-web (the web export
#   against a fresh write) and the safety tools' checks safety-link and safety-check (each against
#   HEAD's own output, computed before the patch);
#   and, when the patch touches web/: typecheck (tsc -b --force), vitest, eslint, vite build, and the
#   deploy's size budget on that build (docs/DEPLOY_BUDGET.md, the deploy gate's own budget.py), in a
#   node_modules view of this scratch's own (its own TypeScript buildinfo and vite and vitest caches);
#   always: every browser the patched tree's scripts can start on --gl swiftshader
#   (tools/browsers/gl_guard.py), the gate's landing-tests (tools/landing/expected_failures.py --check)
#   and this checkout's --validate of the tree's expected-failures file, t2-window, fixtures-check, integrity-tests,
#   layout-tests (the layout probe's own test).
# The gate's steps run by name through this checkout's own tools/gate.sh (HEAD's, in a landing's
# export), on the patched tree, and the checks that judge the tree's data are this checkout's tools
# (tools/landing/README.md lists which): a patch is judged by HEAD's checks; its own apply once it lands.
# If it passes, stage exactly that patch with `git apply --cached <patch>` and commit.
#
#   tools/verify_patch.sh [--test-pkg pkg]... [--shipped-pkg pkg]... [--no-web] [--no-cargo] [--no-gate] patch...
#   (--shipped-pkg: those product crates tested again in their own invocation, as a shipped build
#   resolves their features: without the simulator's sim-checkpoint, which the step asserts first)
#   (after the builds, on the patched tree: the gate's integrity and clones checks and its cheap sync
#   checks perception-sync, humans-sync and devices-sync, with the ratchet; evidence-sync is not run
#   at verify, ~18 min, the deploy gate runs it)
#   TMPDIR (default /tmp) must be at most 45 bytes, or the run stops first (see tmpdir_guard).
#   tools/verify_patch.sh --check        self-test (no builds)
#
# Scratch: code/target-verify/{tree,build,logs,gate,gate-steps,head-steps,web-shadow-*} (gitignored).
# One run at a time (flock).

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SCRATCH="$(realpath -m "${VERIFY_PATCH_DIR:-$ROOT/code/target-verify}")"   # absolute: the gate changes directory
TREE="$SCRATCH/tree"
NODE_BIN="${NODE_BIN:-$HOME/tools/node-v24.22.2-linux-x64/bin}"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
PY="${GATE_PYTHON:-$HOME/tools/venvs/vigil-perception/bin/python}"   # the gate's own default
export PATH="$NODE_BIN:$PATH"
# The environment shared with gate.sh and deploy_web.sh (VIGIL_BROWSER_GL=swiftshader: no browser
# this script or its gate starts may use the shared GPU; web_shadow, each run's own node_modules
# view). The web-test step sources the patched tree's copy on top, so a patch is tested in the
# environment the gate will give it.
. "$ROOT/tools/gate_env.sh"

fail() { echo "ERROR: $*" >&2; exit 1; }

# #218: the IPC tests bind Unix sockets under TMPDIR (std::env::temp_dir()), and a socket path must
# fit sun_path, 108 bytes with its NUL (std's UnixListener::bind refuses a longer one). The longest
# they bind is code/crates/vigil-world/tests/camera_runtime.rs's ns_dir("night") with the ceiling
# node's name (the feed's, vigil-room-feed.sock, is as long):
#   $TMPDIR/vigil-world-camera-runtime-<pid>-night/vigil-ceiling-1.sock
# 62 bytes after TMPDIR with a 7-digit pid (pid_max 4194304), so TMPDIR may have 108 - 1 - 62 = 45.
# (The next longest, vigil-nodes' ns_dir, vigil-ipc's semantics and vigil-room's site_outbox, are 48.)
# A longer TMPDIR fails those tests with a bind error that reads as a broken test, so a run stops
# here, before anything else. Counted in bytes; unset, TMPDIR is /tmp.
TMPDIR_MAX=45
tmpdir_guard() {
  local d="${TMPDIR:-/tmp}" n
  n=$(printf '%s' "$d" | wc -c)
  [ "$n" -le "$TMPDIR_MAX" ] || fail "TMPDIR is $n bytes ($d), over the ${TMPDIR_MAX}-byte limit:" \
    "the IPC tests' Unix socket paths under it would not fit sun_path's 108 bytes (tmpdir_guard in $0);" \
    "set a TMPDIR of at most $TMPDIR_MAX bytes"
}

patches=()
test_pkgs=()
shipped_pkgs=()
web=auto
cargo_on=1
gate_on=1
check=0
while [ $# -gt 0 ]; do
  case "$1" in
    --check) check=1 ;;
    --test-pkg) test_pkgs+=("${2:?--test-pkg needs a package}"); shift ;;
    --shipped-pkg) shipped_pkgs+=("${2:?--shipped-pkg needs a package}"); shift ;;
    --no-web) web=no ;;
    --no-cargo) cargo_on=0 ;;
    --no-gate) gate_on=0 ;;
    -h|--help) sed -n '2,31p' "$0"; exit 0 ;;
    *) patches+=("$1") ;;
  esac
  shift
done

# Make $TREE exactly HEAD: a detached git worktree, reset and cleaned, so a
# previous run's patch leaves nothing behind. Only files that differ are
# rewritten, so cargo's and vite's caches stay valid between runs.
refresh_tree() {
  local sha; sha=$(git -C "$ROOT" rev-parse HEAD)
  if [ ! -e "$TREE/.git" ]; then
    mkdir -p "$SCRATCH"
    git -C "$ROOT" worktree add -q --detach "$TREE" "$sha"
  fi
  # Undo whatever a previous (possibly killed) run applied before moving, or
  # checkout refuses to overwrite the leftover changes.
  git -C "$TREE" reset -q --hard
  git -C "$TREE" clean -q -fdx -e /web/node_modules
  git -C "$TREE" checkout -q --detach "$sha"
  git -C "$TREE" reset -q --hard "$sha"
}

touches_web() { grep -qE '^\+\+\+ b/web/|^--- a/web/' "$@"; }

# The node_modules the web steps and the gate are given a view of (resolved): this checkout's, else
# the first checkout of this repository that has one (a task's worktree has none of its own).
# Never one inside this scratch (its tree is itself a registered worktree, whose link leads to this
# scratch's own view), nor any run's own view (web_shadow's, marked .vigil-shadow): a link to either
# could point at itself. A run that uses another checkout's says so in one line; none at all stops
# the run. (2026-11-13: a run from a worktree without one linked the scratch tree to a missing
# directory, the gate stopped at "gate: ERROR: no node_modules" and the step counted that as no blocks.)
NODE_MODULES_CANDIDATES=()   # the self-test's stand-ins, when set
node_modules() {
  local c r
  local -a cands=()
  if [ ${#NODE_MODULES_CANDIDATES[@]} -gt 0 ]; then
    cands=("${NODE_MODULES_CANDIDATES[@]}")
  else
    cands=("$ROOT/web/node_modules")
    while read -r c; do cands+=("$c/web/node_modules"); done < <(git -C "$ROOT" worktree list --porcelain | sed -n 's/^worktree //p')
  fi
  for c in "${cands[@]}"; do
    r=$(readlink -f "$c") || continue
    [ -d "$r/.bin" ] && [ ! -e "$r/.vigil-shadow" ] || continue
    case "$r/" in "$SCRATCH/"*) continue ;; esac
    echo "$r"
    return 0
  done
  return 1
}

# The gate's definitions every gate run here uses: this checkout's own tools/gate.sh (HEAD's, when a
# landing verifies from its HEAD export), never the patched tree's, so a patch cannot weaken a check
# that judges it. In --tree mode the gate runs this checkout's own tools on the tree's data too.
GATE_SH="$ROOT/tools/gate.sh"
# The deploy gate's steps the gate step runs on the patched tree, by name (--only), so each check has
# its one definition there: the integrity and clones checks, and the cheap sync checks (a published
# copy against what its sync tool makes from the sources; a second or so each). Each sync check is a
# verify step of its own; the rest is gate-integrity.
# (6c86b8d edited a sync source without its output; its verify passed and the deploy gate blocked.)
SYNC_STEPS=(perception-sync humans-sync devices-sync)
GATE_ONLY="integrity,clones,$(IFS=,; echo "${SYNC_STEPS[*]}")"
NOT_AT_VERIFY="not run at verify (evidence-sync, ~18 min; the deploy gate runs it)"
BASELINE_HEAD="# gate steps: $GATE_ONLY"
GATE_HOME=""     # the gate's own dir (default $SCRATCH/gate; the self-test gives its own)
GATE_FAILED=""   # where gate_blocks writes the gate steps that failed or did not run (the tree's run)
# The gate steps run one by one (gate_by_name) have a gate dir of their own: $SCRATCH/gate holds
# exactly one gate run per verify, which the landing scorer finds by its file times.
STEPS_HOME="$SCRATCH/gate-steps"
SHADOW=""        # this scratch's own node_modules view (set below; the self-test gives its own)

# The gate's BLOCK lines for the tree as it is now (sorted): the GATE_ONLY steps plus the ratchet, run
# with $GATE_SH in this scratch's own gate dir (its own lock). Every ratchet line comes from the run's
# ratchet.log (the gate prints only its first 40). A gate step that could not run has no BLOCK line,
# only its summary line; it gives one of its own here. With GATE_FAILED set, the gate steps that
# failed or did not run go there too (gate_failed).
# The gate exits non-zero when it blocks, so its status says nothing; it must have run: its
# summary line printed and no "gate: ERROR". If not, this fails (status 2), never "no blocks".
# GATE_RUN, when set, is the command to read instead (the self-test's stand-in gates).
GATE_RUN=()
gate_blocks() {
  local out run
  if [ ${#GATE_RUN[@]} -eq 0 ]; then
    ln -sfn "$SHADOW" "$TREE/web/node_modules"
    out=$(GATE_DIR="${GATE_HOME:-$SCRATCH/gate}" GATE_NODE_MODULES="$SHADOW" bash "$GATE_SH" --tree "$TREE" --only "$GATE_ONLY" 9>&- 2>&1)
  else
    out=$("${GATE_RUN[@]}" 2>&1)
  fi
  if grep -q '^gate: ERROR' <<<"$out" || ! grep -q '^== gate summary' <<<"$out"; then
    echo "verify_patch: the gate did not run: $(grep -m1 '^gate: ERROR' <<<"$out" || echo 'no gate summary line')" >&2
    return 2
  fi
  run=$(sed -n 's/^gate: .*, logs in //p' <<<"$out" | head -1)
  [ -z "$GATE_FAILED" ] || gate_failed "$out" "$run" > "$GATE_FAILED"
  {
    if [ -n "$run" ] && [ -f "$run/ratchet.log" ]; then
      grep -E '^(BLOCK|CONFIG)' "$run/ratchet.log" || true
    else
      grep -E '^(BLOCK|CONFIG)' <<<"$out" || true
    fi
    sed -n "s/^ *FAIL  \([a-z0-9-]*\) could not run.*/BLOCK   NEW \1: \1: could not run (the gate's own step failed)/p" <<<"$out"
  } | sort -u
}
# The gate steps of one GATE_ONLY run ($1, the gate's output; $2, its run dir) that failed or did
# not run, one line each, `<gate step>: <what>`: a GATE_ONLY step without a line in the gate's
# summary, or with a FAIL line; and, when a findings step ran, a missing ratchet line or a ratchet
# that failed other than by blocking. A ratchet that blocked says `ratchet: K known, B blocking,
# R resolved -> BLOCKED` and its log has exactly B BLOCK lines (and at least one BLOCK or CONFIG
# line): those lines are scored against HEAD's as they always were.
gate_failed() {
  local summary s line log blocks configs
  summary=$(sed -n '/^== gate summary/,$p' <<<"$1")
  for s in ${GATE_ONLY//,/ }; do
    line=$(grep -m1 -E "^  (ok|ran|FAIL)  +$s( |\$)" <<<"$summary" || true)
    if [ -z "$line" ]; then echo "$s: did not run (no line in the gate's summary)"
    elif [[ "$line" == "  FAIL"* ]]; then echo "$s: ${line#  }"; fi
  done
  grep -qE '^  ran   ' <<<"$summary" || return 0
  if [ -n "$2" ] && [ -f "$2/ratchet.log" ]; then log=$(cat "$2/ratchet.log"); else log="$1"; fi
  blocks=$(grep -c '^BLOCK' <<<"$log" || true)
  configs=$(grep -c '^CONFIG' <<<"$log" || true)
  line=$(grep -m1 -E '^  (ok|FAIL)  +ratchet( |$)' <<<"$summary" || true)
  case "$line" in
    "") echo "ratchet: did not run (no line in the gate's summary)" ;;
    "  ok    ratchet "*) ;;
    *)
      if [[ "$line" =~ \(ratchet:\ [0-9]+\ known,\ ([0-9]+)\ blocking,\ [0-9]+\ resolved\ -\>\ BLOCKED\)$ ]] \
          && [ "${BASH_REMATCH[1]}" = "$blocks" ] && [ $((blocks + configs)) -ge 1 ]; then :
      else
        echo "ratchet: did not finish (${line#  }; its log has $blocks BLOCK and $configs CONFIG line(s))"
      fi ;;
  esac
}
# HEAD's blocks into the file $1, written only from a gate that ran: a baseline from a gate that
# did not would compare every patch against nothing. Its first line names the gate steps it ran,
# so a baseline made for other steps is made again.
write_baseline() {
  local lines
  lines=$(gate_blocks) || return 2
  { echo "$BASELINE_HEAD"; printf '%s\n' "$lines" | sed '/^$/d'; } > "$1.tmp"
  mv "$1.tmp" "$1"
}
baseline_current() { [ -f "$1" ] && [ "$(head -1 "$1")" = "$BASELINE_HEAD" ]; }
# The gate lines of verify step $1 (stdin to stdout): a sync step's own (their check is its name),
# for gate-integrity every other line (the integrity checks', clones', CONFIG).
step_lines() {
  awk -v step="$1" -v syncs=" ${SYNC_STEPS[*]} " '
    /^#/ { next }
    { c = ($1 == "BLOCK") ? $3 : ""; sub(/:$/, "", c); own = (c != "" && index(syncs, " " c " ") > 0) }
    (step == "gate-integrity" && !own) || (step != "gate-integrity" && c == step)'
}
# The lines of gate_failed's output (stdin) that are verify step $1's, chosen as step_lines chooses:
# a sync check's own, every other gate step's (integrity, clones, the ratchet) gate-integrity's.
own_failed() {
  awk -v step="$1" -v syncs=" ${SYNC_STEPS[*]} " '
    { s = $1; sub(/:$/, "", s); own = index(syncs, " " s " ") > 0 }
    (step == "gate-integrity" && !own) || (step != "gate-integrity" && s == step)'
}
# One gate step: the patched tree's lines of step $1 ($2, from the one gate run) against HEAD's
# ($3): only lines the patch adds fail it, so a block already on HEAD never fails everyone's verify.
step_new_blocks() {
  local s="$1" base now added
  base=$(step_lines "$s" < "$3")
  now=$(step_lines "$s" < "$2")
  added=$(comm -13 <(printf '%s\n' "$base" | sed '/^$/d') <(printf '%s\n' "$now" | sed '/^$/d'))
  echo "HEAD already blocks on $(printf '%s' "$base" | grep -c . || true) line(s); this patch adds $(printf '%s' "$added" | grep -c . || true)"
  [ -z "$added" ] && return 0
  [ "$s" = gate-integrity ] || echo "$s: the patched tree's published copy is not what its sync tool makes from the sources now; run the tool and commit its output (each line names it):"
  printf '%s\n' "$added"
  return 1
}

# One gate step by name ($1) through $GATE_SH (--full, so every step but the deploy gate's
# landing-empty is reachable), on the tree as it is now, in STEPS_HOME, with this scratch's cargo
# build dir (gate.sh takes GATE_TARGET_DIR, not CARGO_TARGET_DIR) and node_modules view. Prints the
# gate's output and sets STEP_RUN to its run dir. Status 0 only when the gate ran and its summary is
# exactly the line `ok    $1`; 1 when that step failed; 2 when the gate did not run, the step did
# not run (it is no step of $GATE_SH) or the gate ran anything else. STEP_ENV is more environment for
# the gate (robot-files-strays' GIT_INDEX_FILE); STEP_GATE_RUN, when set, a stand-in gate (self-test).
STEP_RUN=""
STEP_ENV=()
STEP_GATE_RUN=()
gate_by_name() {
  local s="$1" out summary line
  STEP_RUN=""
  if [ ${#STEP_GATE_RUN[@]} -eq 0 ]; then
    mkdir -p "$STEPS_HOME"
    ln -sfn "$SHADOW" "$TREE/web/node_modules"
    out=$(env "${STEP_ENV[@]}" GATE_DIR="$STEPS_HOME" GATE_TARGET_DIR="$SCRATCH/build" GATE_NODE_MODULES="$SHADOW" \
      bash "$GATE_SH" --full --tree "$TREE" --only "$s" 9>&- 2>&1)
  else
    out=$("${STEP_GATE_RUN[@]}" 2>&1)
  fi
  printf '%s\n' "$out"
  if grep -q '^gate: ERROR' <<<"$out" || ! grep -q '^== gate summary' <<<"$out"; then
    echo "verify_patch: gate step $s: the gate did not run"
    return 2
  fi
  STEP_RUN=$(sed -n 's/^gate: .*, logs in //p' <<<"$out" | head -1)
  summary=$(sed -n '/^== gate summary/,$p' <<<"$out" | grep -E '^  (ok|ran|FAIL)  +' || true)
  line=$(grep -m1 -E "^  (ok|ran|FAIL)  +$s( |\$)" <<<"$summary" || true)
  if [ -z "$line" ]; then
    echo "verify_patch: gate step $s did not run (no line in the gate's summary: is it a step of $GATE_SH?)"
    return 2
  fi
  if [ "$summary" != "$line" ]; then
    echo "verify_patch: gate step $s: the gate ran more than that step:"
    printf '%s\n' "$summary"
    return 2
  fi
  case "$line" in "  ok    $s "*) return 0 ;; esac
  echo "verify_patch: gate step $s: ${line#  }"
  return 1
}

# HEAD's own output of the steps the patched tree is compared with: robot-files-strays' and
# robot-files-web's FAIL lines, and the safety tools' stdout and safety-check's report. From $GATE_SH
# on $TREE before the patch (its index is HEAD's), so both sides have one definition; kept per HEAD
# and definition in $HEAD_STEPS (never under gate-baseline/, which the landing scorer reads). Each
# step's .status (ok, FAIL or "did not run") is written last.
HEAD_COMPARED=(robot-files-strays robot-files-web safety-link safety-check)
HEAD_STEPS=""
# A safety tool's stdout in gate run $1 for step $2, without the one path-bearing line (`wrote
# <run>/<step>.json`, safety-check's report).
step_stdout() { grep -vxF "wrote $1/$2.json" "$1/$2.out" || true; }
head_step() {
  local s="$1" h="$HEAD_STEPS/$1" rc=0
  mkdir -p "$HEAD_STEPS"
  gate_by_name "$s" > "$h.log" 2>&1 || rc=$?
  if [ -n "$STEP_RUN" ]; then
    if [ -f "$STEP_RUN/$s.out" ]; then step_stdout "$STEP_RUN" "$s" > "$h.out"; fi
    if [ -f "$STEP_RUN/$s.json" ]; then cp "$STEP_RUN/$s.json" "$h.json"; fi
    if [ -f "$STEP_RUN/$s.log" ]; then
      { grep '^FAIL ' "$STEP_RUN/$s.log" || true; } | sort -u > "$h.lines"
      if grep -qxE 'check: (OK|FAILED)' "$STEP_RUN/$s.log"; then : > "$h.finished"; fi
    fi
  fi
  case "$rc" in 0) echo ok ;; 1) echo FAIL ;; *) echo "did not run" ;; esac > "$h.status"
}
# A safety tool's check (gate step $1) on the patched tree: the step ok, and its stdout, and
# safety-check's report (which also carries the limits), the same as HEAD's (both in one build dir,
# never against a committed file); when HEAD's own did not pass, nothing is compared (a patch may fix
# it). stdout only: cargo's own output differs between builds.
same_output() {
  local s="$1" h="$2" run="$3" rc=0
  if [ "$(cat "$h.status" 2>/dev/null || echo 'no record')" != ok ]; then
    echo "HEAD's own $s did not pass ($(cat "$h.status" 2>/dev/null || echo 'no record')): nothing to compare with"
    return 0
  fi
  if [ "$(step_stdout "$run" "$s")" != "$(cat "$h.out")" ]; then
    echo "$s: the patched tree's stdout differs from HEAD's:"
    diff -u --label "HEAD's" --label "the patched tree's" "$h.out" <(step_stdout "$run" "$s") | head -40 || true
    rc=1
  fi
  if [ -f "$h.json" ] && ! cmp -s "$h.json" "$run/$s.json"; then
    echo "$s: the patched tree's report ($s.json, with the limits) differs from HEAD's:"
    diff -u --label "HEAD's" --label "the patched tree's" "$h.json" "$run/$s.json" | head -40 || true
    rc=1
  fi
  [ "$rc" = 1 ] || echo "$s: the patched tree's stdout$([ -f "$h.json" ] && echo ' and report') are HEAD's"
  return "$rc"
}
head_compared() {
  gate_by_name "$1" || return 1
  same_output "$1" "$HEAD_STEPS/$1" "$STEP_RUN"
}
# The patched tree's index in the file $1: HEAD's tree plus every patch (git apply --cached), so a
# file a patch adds or deletes is tracked as the commit will have it. $TREE's own index stays HEAD's
# (the patches are applied to its files only) for every other check.
applied=()
strays_index() {
  local p
  GIT_INDEX_FILE="$1" git -C "$TREE" read-tree HEAD || return 1
  for p in "${applied[@]}"; do GIT_INDEX_FILE="$1" git -C "$TREE" apply --cached "$p" || return 1; done
  [ -n "$(GIT_INDEX_FILE="$1" git -C "$TREE" diff --cached --name-only HEAD)" ] \
    || { echo "verify_patch: the patches changed no path in the index $1"; return 1; }
}
# A vigil_robot_files check's FAIL lines (gate step $3: robot-files-strays or robot-files-web) in the
# patched tree's step log $2 against HEAD's ($1, its record): only a line HEAD's lacks fails (phase B's
# own lines are HEAD's until phase C clears them); one of HEAD's the tree no longer has is named, never
# failed. When HEAD's own run did not finish, every line counts as added. Both runs are on $TREE, so
# a line that names a path names the same one.
step_lines_compare() {
  local base="" now added dropped s="$3"
  if [ -f "$1.finished" ]; then
    base=$(cat "$1.lines")
  else
    echo "HEAD's own $s did not finish ($(cat "$1.status" 2>/dev/null || echo 'no record')): every line counts as added"
  fi
  now=$({ grep '^FAIL ' "$2" || true; } | sort -u)
  added=$(comm -13 <(printf '%s\n' "$base" | sed '/^$/d') <(printf '%s\n' "$now" | sed '/^$/d'))
  dropped=$(comm -23 <(printf '%s\n' "$base" | sed '/^$/d') <(printf '%s\n' "$now" | sed '/^$/d'))
  echo "HEAD has $(printf '%s' "$base" | grep -c . || true) $s line(s); this patch adds $(printf '%s' "$added" | grep -c . || true) and removes $(printf '%s' "$dropped" | grep -c . || true) of HEAD's"
  [ -z "$dropped" ] || { echo "removed (not a failure):"; printf '%s\n' "$dropped"; }
  [ -z "$added" ] && return 0
  echo "added:"
  printf '%s\n' "$added"
  return 1
}
# A vigil_robot_files check (gate step $1) on the patched tree, against HEAD's: it fails when the
# check did not finish (no `check:` line), or on a line HEAD's lacks.
lines_step() {
  local s="$1" rc=0
  gate_by_name "$s" || rc=$?
  if [ "$rc" -gt 1 ] || [ -z "$STEP_RUN" ] || ! grep -qxE 'check: (OK|FAILED)' "$STEP_RUN/$s.log"; then
    echo "verify_patch: $s did not finish (no 'check:' line in its log)"
    return 1
  fi
  step_lines_compare "$HEAD_STEPS/$s" "$STEP_RUN/$s.log" "$s"
}
# robot-files-strays on the patched tree, its git reading the patched tree's index.
strays_step() {
  local idx="$STEPS_HOME/strays.index" rc=0
  mkdir -p "$STEPS_HOME"
  strays_index "$idx" || { echo "verify_patch: could not make the patched tree's index $idx"; return 1; }
  STEP_ENV=(GIT_INDEX_FILE="$idx")
  lines_step robot-files-strays || rc=$?
  STEP_ENV=()
  return "$rc"
}

if [ "$check" = 1 ]; then
  bash -n "$0" || fail "syntax"
  # #205: no git the self-test runs (in its own repository, or this script's functions it drives
  # there) inherits a variable that sends git to another repository, work tree or index.
  . "$ROOT/tools/provenance/git_env.sh" && vigil_git_own_repo || fail "tools/provenance/git_env.sh"
  git -C "$ROOT" rev-parse --short HEAD >/dev/null || fail "not a git checkout"
  t="$SCRATCH/selftest"
  mkdir -p "$t/tree"
  # Its own repository: inside the main checkout, git apply would resolve paths
  # against the main repository root and silently skip them.
  [ -e "$t/tree/.git" ] || git init -q "$t/tree"
  # From the repository's top: git archive takes paths below its directory, and this script may run
  # from an export of HEAD's tools inside a checkout.
  top=$(git -C "$ROOT" rev-parse --show-toplevel)
  git -C "$top" archive HEAD README.md | tar -x -C "$t/tree"
  [ -f "$t/tree/README.md" ] || fail "export did not produce README.md"
  g() { git -C "$t/tree" -c user.name=verify -c user.email=verify@localhost "$@"; }
  g add README.md && g commit -q --allow-empty -m base
  echo "verify_patch self-test line" >> "$t/tree/README.md"
  g diff > "$t/p.patch"
  g checkout -q README.md
  g apply --check "$t/p.patch" && g apply "$t/p.patch" || fail "patch did not apply"
  grep -q "verify_patch self-test line" "$t/tree/README.md" || fail "patch not applied"
  ! touches_web "$t/p.patch" || fail "touches_web false positive"
  printf '+++ b/web/src/x.ts\n' > "$t/w.patch"
  touches_web "$t/w.patch" || fail "touches_web misses web/"
  # The usage (-h) is the header, ending at the --check line.
  [ "$(sed -n 's/.*sed -n .2,\([0-9]*\)p.*/\1/p' "$0" | head -1)" = "$(grep -n '^#   tools/verify_patch.sh --check ' "$0" | cut -d: -f1)" ] \
    || fail "-h does not print the header through its --check line"
  # #218, the TMPDIR guard, as a run meets it: this script itself, with only TMPDIR changed (paths
  # never made). Over the limit, a run stops at the guard before its patch is even looked for (one
  # that does not exist is given); at the limit, or unset (/tmp), it goes on to its first check (no
  # patch given). In bytes: in a UTF-8 locale a two-byte character counts two.
  nopatch="$t/tmpdir-guard-no-such.patch"
  [ ! -e "$nopatch" ] || fail "$nopatch exists: the TMPDIR guard's case needs a patch that does not"
  tmpdir_case() {   # $1: 1 when refused; the rest, env's arguments for TMPDIR
    local refused="$1" out rc=0; shift
    if [ "$refused" = 1 ]; then
      out=$(env "$@" LC_ALL=C.UTF-8 bash "$0" "$nopatch" 2>&1) || rc=$?
      [ "$rc" = 1 ] && [ "$(grep -c . <<<"$out")" = 1 ] && grep -q '^ERROR: TMPDIR is 46 bytes (.*), over the 45-byte limit:' <<<"$out" \
        || fail "TMPDIR ($*) was not refused before anything else (status $rc): $out"
    else
      out=$(env "$@" LC_ALL=C.UTF-8 bash "$0" 2>&1) || rc=$?
      [ "$out" = "ERROR: give the patch file(s) (see --help)" ] || fail "TMPDIR ($*) did not pass the guard to the first check: $out"
    fi
  }
  e=$(printf '\303\251')   # one character, two bytes
  tmpdir_case 0 -u TMPDIR
  tmpdir_case 0 TMPDIR="/$(printf '%044d' 0)"       # 45 bytes
  tmpdir_case 0 TMPDIR="/$e$(printf '%042d' 0)"     # 45 bytes, 44 characters
  tmpdir_case 1 TMPDIR="/$(printf '%045d' 0)"       # 46 bytes
  tmpdir_case 1 TMPDIR="/$e$(printf '%043d' 0)"     # 46 bytes, 45 characters
  # The deploy-size step's tools (budget.py's own tests run in the gate, against one commit's files).
  [ -x "$PY" ] || fail "no Python for the deploy-size step at $PY (set GATE_PYTHON)"
  [ -f "$ROOT/tools/deploy_budget/budget.py" ] || fail "tools/deploy_budget/budget.py missing"
  # The ts-sync step's tool, and that the step runs with the cargo steps.
  "$PY" "$ROOT/tools/contract/ts_sync.py" --self-test > /dev/null || fail "tools/contract/ts_sync.py --self-test"
  grep -q '^  step ts-sync ' "$0" || fail "no ts-sync step"
  # The browser-gl step's tool: its own cases, then this checkout's scripts.
  "$PY" "$ROOT/tools/browsers/gl_guard.py" --check --root "$ROOT" > /dev/null || fail "tools/browsers/gl_guard.py --check"
  grep -q '^step browser-gl ' "$0" || fail "no browser-gl step"
  # The landing's checks: the gate's landing-tests (every level) runs here too, with the same command;
  # the deploy gate's landing-empty (open entries) never does, nor is it among the gate steps run here.
  [ "$(grep '^step landing-tests ' "$0")" = "$(grep '^  step landing-tests ' "$ROOT/tools/gate.sh" | sed 's/^  //')" ] \
    || fail "the landing-tests step is not the gate's own command"
  ! grep -qE '^ *step landing-empty' "$0" && [[ ",$GATE_ONLY," != *",landing-empty,"* ]] \
    || fail "verify runs the deploy gate's landing-empty step"
  python3 -I "$ROOT/tools/landing/expected_failures.py" --check > /dev/null 2>&1 || fail "tools/landing/expected_failures.py --check"
  grep -q "^step landing-validate python3 -I \"\$ROOT/tools/landing/expected_failures.py\" --validate \"\$TREE/" "$0" \
    || fail "the tree's expected-failures file is not validated by this checkout's tool"
  # The web tests run in the patched tree's gate environment (tools/gate_env.sh), as the gate runs
  # them: a test that holds only outside it passed here once and blocked the deploy (ac787e8).
  grep -q "^  step web-test bash -c \". '\$TREE/tools/gate_env.sh' && " "$0" || fail "web-test does not source the tree's tools/gate_env.sh"
  grep -q '^\. "\$ROOT/tools/gate_env.sh"' "$ROOT/tools/gate.sh" || fail "tools/gate.sh does not source tools/gate_env.sh"
  # Every cargo test line runs every test binary (see the cargo-test step).
  [ "$(grep 'step cargo-test' "$0" | grep -vc -- '--no-fail-fast')" = 0 ] || fail "a cargo-test step lacks --no-fail-fast"
  # The shipped-configuration step (--shipped-pkg): its own cargo invocation, the feature
  # firewall (DEP-02) on the same packages before the tests, and the firewall's own self-test.
  shipped_step=cargo-test-shipped
  shipped=$(grep "^    step $shipped_step " "$0") || fail "no $shipped_step step"
  grep -q "feature_firewall.py' .* && cd .* test --release --no-fail-fast \${sargs\[\*\]}" <<<"$shipped" \
    || fail "cargo-test-shipped does not run the feature firewall on its packages before testing them"
  ! grep -q 'test_pkgs\|\${args' <<<"$shipped" || fail "cargo-test-shipped shares the --test-pkg invocation"
  "$PY" "$ROOT/tools/provenance/feature_firewall.py" --check > /dev/null || fail "tools/provenance/feature_firewall.py --check"
  # Every gate run here is $GATE_SH's (this checkout's), never the tree's own gate.sh; the steps run by
  # name have their own gate dir, and none sits between the one GATE_ONLY run and gate-integrity
  # (the landing scorer finds that run by file times, and reads nothing new under gate-baseline/).
  ! grep -qE '"\$TREE/tools/gate[.]sh"' "$0" || fail "a gate run uses the patched tree's own gate.sh"
  [ "$(grep -c 'bash "\$GATE_SH"' "$0")" = 2 ] || fail "a gate run here is not \$GATE_SH's"
  [ "$(grep -A1 '^  gate_blocks > "\$LOG/gate-lines.txt"' "$0" | tail -1)" = '  step gate-integrity gate_step gate-integrity' ] \
    || fail "a step runs between the gate run and gate-integrity"
  # robot-files-web is the deploy gate's (two-space indent: no level condition), with the documented
  # --web-out command's inputs, and compared with HEAD's lines.
  [ "$(grep -c '^  step robot-files-web cargo_bin vigil-hw vigil_robot_files --check --web-out "\$TREE/web/public/hardware" \\$' "$ROOT/tools/gate.sh")" = 1 ] \
    && grep -A1 '^  step robot-files-web ' "$ROOT/tools/gate.sh" | tail -1 \
      | grep -qxF '    --mujoco "$TREE/hardware/robot/mujoco_checks.json" --safety "$TREE/hardware/robot/safety_checks.json" --repo "$TREE"' \
    || fail "tools/gate.sh's robot-files-web is not the deploy gate's --check of the documented --web-out export"
  [[ " ${HEAD_COMPARED[*]} " == *" robot-files-web "* ]] && grep -q '^  step robot-files-web lines_step robot-files-web$' "$0" \
    || fail "robot-files-web is not compared with HEAD's lines"
  for s in fixtures-tests robot-files-strays robot-files-web safety-link safety-check t2-window fixtures-check integrity-tests layout-tests; do
    grep -qE "^ +step $s " "$ROOT/tools/gate.sh" || fail "tools/gate.sh has no step $s"
    [ "$(grep -nE "^ *step $s " "$0" | cut -d: -f1)" -lt "$(grep -n '^  gate_blocks > "\$LOG/gate-lines.txt"' "$0" | cut -d: -f1)" ] \
      || fail "the $s step is not before the gate run"
  done
  # #190: every link of the tree's web/node_modules is this scratch's own view; no typecheck takes a
  # buildinfo's word (verify's, the gate's); the deploy builds HEAD's export in a view of its own run,
  # and nothing else in deploy_web.sh builds web/.
  [ "$(grep -E '^ *ln -sfn ' "$0" | grep -vc '"\$SHADOW"')" = 0 ] || fail 'a step links node_modules other than $SHADOW'
  grep -q "^  step web-typecheck bash -c \"cd '\$TREE/web' && npx tsc -b --force\"" "$0" || fail "web-typecheck trusts a buildinfo (no --force)"
  grep -q '^  step typecheck in_web npx tsc -b --force$' "$ROOT/tools/gate.sh" || fail "the gate's typecheck trusts a buildinfo (no --force)"
  grep -qxF 'web_build_in_shadow "$SRC_ROOT" "$shadow_root"' "$ROOT/tools/deploy_web.sh" \
    && ! grep -vE '^ *#' "$ROOT/tools/deploy_web.sh" | grep -qE 'npm run build|vite build|\btsc\b' \
    || fail "tools/deploy_web.sh builds web/ other than through web_build_in_shadow"
  # The sync tools' --root (the gate runs this checkout's copies on the tree): their own cases.
  python3 -I -m unittest discover -q -s "$ROOT/tools/devices" -p 'test_sync_web.py' > "$t/devices-root.log" 2>&1 \
    || fail "tools/devices/test_sync_web.py (see $t/devices-root.log)"
  python3 -I -m unittest discover -q -s "$ROOT/tools/humans" -p 'test_sync_web.py' > "$t/humans-root.log" 2>&1 \
    || fail "tools/humans/test_sync_web.py (see $t/humans-root.log)"
  # The gate step: a gate that stopped with "gate: ERROR", or ended without its summary line,
  # fails the step (never "no blocks") and writes no baseline; a gate that ran gives its BLOCK lines.
  printf 'gate: ERROR: no node_modules at /nowhere (npm ci in web/, or set GATE_NODE_MODULES)\n' > "$t/gate-error.out"
  printf 'gate: x+tree (deploy) in /t, logs in /t/runs/x-1\nBLOCK   DUP-02 clones: a ~ a: 1 clone(s)\n' > "$t/gate-cut.out"
  printf 'gate: x+tree (deploy) in /t\nBLOCK   DUP-02 clones: a ~ a: 1 clone(s)\nBLOCK   DUP-02 clones: a ~ a: 1 clone(s)\n== gate summary (HEAD x+tree, deploy, 1 s)\ngate: BLOCKED\n' > "$t/gate-ran.out"
  for bad in gate-error gate-cut; do
    GATE_RUN=(cat "$t/$bad.out")
    if gate_blocks > /dev/null 2>&1; then fail "the gate step took a gate that did not run ($bad) for no blocks"; fi
    if write_baseline "$t/$bad.baseline" 2> /dev/null || [ -e "$t/$bad.baseline" ]; then
      fail "a baseline was written from a gate that did not run ($bad)"
    fi
  done
  GATE_RUN=(cat "$t/gate-ran.out")
  [ "$(gate_blocks)" = "BLOCK   DUP-02 clones: a ~ a: 1 clone(s)" ] || fail "the gate's BLOCK lines were not read"
  { write_baseline "$t/ran.baseline" && [ -s "$t/ran.baseline" ]; } || fail "no baseline from a gate that ran"
  baseline_current "$t/ran.baseline" || fail "a baseline just written is not current"
  printf 'BLOCK   DUP-02 clones: a ~ a: 1 clone(s)\n' > "$t/old.baseline"
  ! baseline_current "$t/old.baseline" || fail "a baseline that does not name its gate steps (made for others) was reused"
  # A gate step that could not run (no BLOCK line, only its summary line) blocks its verify step.
  printf 'gate: x+tree (deploy) in /t\n== gate summary (HEAD x+tree, deploy, 1 s)\n  FAIL  devices-sync could not run (log: /t/devices-sync.log)\ngate: BLOCKED\n' > "$t/gate-norun.out"
  GATE_RUN=(cat "$t/gate-norun.out")
  [ "$(gate_blocks | step_lines devices-sync)" = "BLOCK   NEW devices-sync: devices-sync: could not run (the gate's own step failed)" ] \
    || fail "a gate step that could not run gave no line of its own"
  # A failing gate step is a failing verify step, its own (a sync check's) or gate-integrity's: a step
  # that could not run or has no summary line, a ratchet that crashed or whose count is not its BLOCK
  # lines' fails it; a ratchet that blocked on exactly its lines does not (they are scored as before).
  ran_lines="  ran   integrity (1 s)\n  ran   clones (1 s)\n  ran   perception-sync (0 s)\n  ran   humans-sync (0 s)\n"
  blk='BLOCK   DUP-02 clones: a ~ b: 1 clone(s) (new)\n'
  printf "gate: x+tree (deploy) in /t\n${blk}${blk/a ~ b/c ~ d}== gate summary (HEAD x+tree, deploy, 1 s)\n${ran_lines}  ran   devices-sync (0 s)\n  FAIL  ratchet (ratchet: 0 known, 2 blocking, 0 resolved -> BLOCKED)\ngate: BLOCKED\n" > "$t/gate-blocked.out"
  printf "gate: x+tree (deploy) in /t\n${blk}== gate summary (HEAD x+tree, deploy, 1 s)\n${ran_lines}  ran   devices-sync (0 s)\n  FAIL  ratchet (ratchet: 0 known, 2 blocking, 0 resolved -> BLOCKED)\ngate: BLOCKED\n" > "$t/gate-count.out"
  printf "gate: x+tree (deploy) in /t\n== gate summary (HEAD x+tree, deploy, 1 s)\n${ran_lines}  ran   devices-sync (0 s)\n  FAIL  ratchet (KeyError: 'findings')\ngate: BLOCKED\n" > "$t/gate-crash.out"
  printf "gate: x+tree (deploy) in /t\n== gate summary (HEAD x+tree, deploy, 1 s)\n${ran_lines}  ok    ratchet (ratchet: 0 known, 0 blocking, 0 resolved)\ngate: PASS\n" > "$t/gate-nodevices.out"
  printf "gate: x+tree (deploy) in /t\n== gate summary (HEAD x+tree, deploy, 1 s)\n${ran_lines}  FAIL  devices-sync could not run (log: /t/devices-sync.log)\n  ok    ratchet (ratchet: 0 known, 0 blocking, 0 resolved)\ngate: BLOCKED\n" > "$t/gate-couldnot.out"
  GATE_FAILED="$t/gate-failed.txt"
  for case in "gate-blocked " "gate-count gate-integrity" "gate-crash gate-integrity" "gate-nodevices devices-sync" "gate-couldnot devices-sync"; do
    read -r name want <<<"$case"
    GATE_RUN=(cat "$t/$name.out")
    gate_blocks > /dev/null
    for s in gate-integrity "${SYNC_STEPS[@]}"; do
      got=$(own_failed "$s" < "$GATE_FAILED")
      if [ "$s" = "$want" ]; then [ -n "$got" ] || fail "$name: the $s step did not fail ($(cat "$GATE_FAILED"))"
      else [ -z "$got" ] || fail "$name: the $s step failed: $got"; fi
    done
  done
  grep -q '^devices-sync: did not run ' <(GATE_RUN=(cat "$t/gate-nodevices.out"); gate_blocks > /dev/null; cat "$GATE_FAILED") \
    || fail "a gate step with no summary line was not named as not run"
  GATE_FAILED=""
  GATE_RUN=()
  # A gate step run by name passes only on its own ok line: it fails when the step failed, did not run
  # (no line: a step $GATE_SH lacks) or the gate ran more, and when the gate did not run at all.
  for case in "0 ok    fixtures-check (1 s)" "1 FAIL  fixtures-check (1 s, log: /t/fixtures-check.log)" \
              "2 ok    integrity-tests (1 s)" "2 ok    fixtures-check (1 s)\n  ok    integrity-tests (1 s)"; do
    want=${case%% *}
    printf "gate: x+tree (full) in /t, logs in /t/runs/x-1\n== gate summary (HEAD x+tree, full, 1 s)\n  ${case#* }\n" > "$t/by-name.out"
    STEP_GATE_RUN=(cat "$t/by-name.out")
    rc=0; gate_by_name fixtures-check > "$t/by-name.log" || rc=$?
    [ "$rc" = "$want" ] || fail "a by-name gate step with \"${case#* }\" gave $rc, not $want"
  done
  STEP_GATE_RUN=(cat "$t/gate-error.out")
  rc=0; gate_by_name fixtures-check > /dev/null || rc=$?
  [ "$rc" = 2 ] || fail "a by-name gate step took a gate that did not run for a pass"
  STEP_GATE_RUN=()
  # The safety tools' outputs against HEAD's: equal stdout and report pass; a changed number fails and
  # shows it; HEAD's own failure is compared with nothing; the report's path line is not compared.
  c="$t/compare"
  mkdir -p "$c/head" "$c/run"
  printf 'ok\n' > "$c/head/safety-check.status"
  printf 'Bumper contact\n    Speed at contact  0.140 m/s\ncheck: OK\n' > "$c/head/safety-check.out"
  printf '{"limits": [1.0]}\n' > "$c/head/safety-check.json"
  printf 'Bumper contact\n    Speed at contact  0.140 m/s\nwrote %s/safety-check.json\ncheck: OK\n' "$c/run" > "$c/run/safety-check.out"
  cp "$c/head/safety-check.json" "$c/run/safety-check.json"
  same_output safety-check "$c/head/safety-check" "$c/run" > /dev/null || fail "the same safety output differed from HEAD's"
  printf '{"limits": [1.5]}\n' > "$c/run/safety-check.json"
  ! same_output safety-check "$c/head/safety-check" "$c/run" > "$c/out.txt" && grep -q 'with the limits) differs' "$c/out.txt" \
    || fail "a changed limit in the safety report passed"
  cp "$c/head/safety-check.json" "$c/run/safety-check.json"
  sed -i 's/0.140/0.150/' "$c/run/safety-check.out"
  ! same_output safety-check "$c/head/safety-check" "$c/run" > "$c/out.txt" && grep -q '^+    Speed at contact  0.150' "$c/out.txt" \
    || fail "a changed safety number passed, or was not shown"
  printf 'FAIL\n' > "$c/head/safety-check.status"
  same_output safety-check "$c/head/safety-check" "$c/run" > /dev/null || fail "a patch was failed against HEAD's own failing safety check"
  # robot-files-strays against HEAD's: HEAD's lines alone pass; a line the patch adds fails; a line it
  # removes is named, not failed; when HEAD's own run did not finish, every line counts.
  printf 'FAIL stray check: a is tracked but no hardware generator writes it\nFAIL stray check: b is written by a hardware generator but not tracked\n' > "$c/head/strays.lines"
  : > "$c/head/strays.finished"
  { echo "warning: unused"; cat "$c/head/strays.lines"; echo "check: FAILED"; } > "$c/run/strays.log"
  step_lines_compare "$c/head/strays" "$c/run/strays.log" robot-files-strays > "$c/out.txt" && grep -q 'adds 0 and removes 0' "$c/out.txt" \
    || fail "HEAD's own strays lines failed the step"
  echo "FAIL stray check: web/public/hardware/x.json is tracked but no hardware generator writes it" >> "$c/run/strays.log"
  ! step_lines_compare "$c/head/strays" "$c/run/strays.log" robot-files-strays > "$c/out.txt" && grep -q '^FAIL stray check: web/public/hardware/x.json' "$c/out.txt" \
    || fail "a stray the patch adds passed"
  { echo "FAIL stray check: a is tracked but no hardware generator writes it"; echo "check: FAILED"; } > "$c/run/strays.log"
  step_lines_compare "$c/head/strays" "$c/run/strays.log" robot-files-strays > "$c/out.txt" && grep -q 'removes 1' "$c/out.txt" \
    || fail "a strays line the patch removes failed the step, or was not named"
  cp "$c/head/strays.lines" "$c/head/strays-unfinished.lines"
  printf 'did not run\n' > "$c/head/strays-unfinished.status"
  ! step_lines_compare "$c/head/strays-unfinished" "$c/run/strays.log" robot-files-strays > /dev/null || fail "lines passed against a HEAD run that did not finish"
  # robot-files-web against HEAD's, by the same rule: a fresh export on both sides passes; a drift the
  # patch adds fails and is shown; the same drift already on HEAD does not fail. The stand-in lines are
  # the binary's own: its source prints `FAIL <failure>` and `check: OK|FAILED`, with this failure's
  # text, and vigil-hw tests/web_export_check.rs asserts the binary prints exactly these on a drift.
  bin="$ROOT/code/crates/vigil-hw/src/bin/vigil_robot_files.rs"
  for s in 'println!("FAIL {f}");' 'println!("check: {}", if failures.is_empty() { "OK" } else { "FAILED" });' \
           '"{} differs from a fresh write: rerun vigil_robot_files --web-out"'; do
    grep -qF "$s" "$bin" || fail "vigil_robot_files no longer prints the robot-files-web lines this self-test stands in for ($s)"
  done
  web_line="FAIL $c/tree/web/public/hardware/robot.json differs from a fresh write: rerun vigil_robot_files --web-out"
  : > "$c/head/web.lines"; : > "$c/head/web.finished"
  printf 'mass 22.0 kg\ncheck: OK\n' > "$c/run/web.log"
  step_lines_compare "$c/head/web" "$c/run/web.log" robot-files-web > "$c/out.txt" \
    && grep -qx "HEAD has 0 robot-files-web line(s); this patch adds 0 and removes 0 of HEAD's" "$c/out.txt" \
    || fail "a fresh web export failed robot-files-web"
  printf 'mass 22.0 kg\n%s\ncheck: FAILED\n' "$web_line" > "$c/run/web.log"
  ! step_lines_compare "$c/head/web" "$c/run/web.log" robot-files-web > "$c/out.txt" && grep -qxF "$web_line" "$c/out.txt" \
    || fail "a web export drift the patch adds passed robot-files-web, or was not shown"
  printf '%s\n' "$web_line" > "$c/head/web.lines"
  step_lines_compare "$c/head/web" "$c/run/web.log" robot-files-web > /dev/null || fail "a web export drift already on HEAD failed robot-files-web"
  # The patched tree's index: a file the patch adds is tracked in it, never in the tree's own index.
  printf 'diff --git a/b50-added.txt b/b50-added.txt\nnew file mode 100644\n--- /dev/null\n+++ b/b50-added.txt\n@@ -0,0 +1 @@\n+b50 self-test\n' > "$t/add.patch"
  ( TREE="$t/tree"; applied=("$t/add.patch"); strays_index "$t/strays.index" ) || fail "no index of the patched tree"
  GIT_INDEX_FILE="$t/strays.index" g ls-files --error-unmatch b50-added.txt > /dev/null 2>&1 || fail "the patched tree's index lacks the added file"
  ! g ls-files --error-unmatch b50-added.txt > /dev/null 2>&1 || fail "the tree's own index took the patch's file"
  # node_modules: a checkout's own (resolved); never one inside this scratch, nor a run's own view.
  # web_shadow: a view links the packages, .bin and .package-lock.json; its caches are its own; it is
  # refused as a source, and so is a view onto its own source.
  nm="$t/nm-src/node_modules"
  mkdir -p "$nm/.bin" "$nm/pkg-a" "$nm/@scope/b" "$nm/.tmp" "$nm/.vitest-cache"
  : > "$nm/.package-lock.json"; : > "$nm/.tmp/tsconfig.app.tsbuildinfo"
  web_shadow "$nm" "$t/view/node_modules" || fail "web_shadow made no view"
  for e in pkg-a @scope .bin .package-lock.json; do
    [ "$(readlink "$t/view/node_modules/$e")" = "$(readlink -f "$nm")/$e" ] || fail "the view does not link $e"
  done
  [ ! -e "$t/view/node_modules/.tmp" ] && [ ! -e "$t/view/node_modules/.vitest-cache" ] || fail "the view shares a cache"
  ! web_shadow "$t/view/node_modules" "$t/view2/node_modules" 2> /dev/null || fail "a view was taken for a node_modules"
  ! web_shadow "$nm" "$t/nm-src/node_modules" 2> /dev/null || fail "a view was made onto its own source"
  ! web_shadow "$nm" "$t/view3/modules" 2> /dev/null || fail "a view not named node_modules was made"
  mkdir -p "$t/scratch/tree-nm/.bin"
  [ -L "$t/view-link" ] || ln -s "$t/view/node_modules" "$t/view-link"
  [ "$(SCRATCH="$t/scratch"; NODE_MODULES_CANDIDATES=("$t/view-link" "$t/scratch/tree-nm" "$nm"); node_modules)" = "$(readlink -f "$nm")" ] \
    || fail "node_modules() took a view, or a path inside the scratch, for a node_modules"
  [ -z "$(SCRATCH="$t/nm-src"; NODE_MODULES_CANDIDATES=("$nm"); node_modules || true)" ] || fail "node_modules() took one inside the scratch"
  GATE_RUN=()
  # The gate steps: the sync checks run through $GATE_SH by name (one definition, its `synced` steps:
  # this checkout's sync tools on the tree), evidence-sync is left to the deploy gate and said so; each
  # sync check's lines are its own step's, every other line gate-integrity's; a line already on HEAD
  # never fails a step.
  for s in "${SYNC_STEPS[@]}"; do
    grep -q "^  synced $s " "$ROOT/tools/gate.sh" || fail "tools/gate.sh has no synced step $s"
  done
  grep -q '^  for s in "${SYNC_STEPS\[@\]}"; do step "$s" gate_step "$s"; done' "$0" || fail "no verify step per sync check"
  [[ ",$GATE_ONLY," != *",evidence-sync,"* ]] || fail "evidence-sync (~18 min) is in the verify's gate steps"
  grep -q '^  echo "  skip  \$NOT_AT_VERIFY"' "$0" || fail "the verify does not say evidence-sync is not run"
  printf '%s\n' "$BASELINE_HEAD" \
    "BLOCK   D-21 provenance: devices/manifest.json:generator: manifest has no 'generator' (D-21 is open, but this instance is new)" \
    "BLOCK   E-18 perception-sync: web/public/perception/report.json: tools/perception/sync_web.py --check failed: check: 1 problem(s) (new finding)" \
    > "$t/lines-head.txt"
  printf '%s\n' \
    "BLOCK   D-21 provenance: devices/manifest.json:generator: manifest has no 'generator' (D-21 is open, but this instance is new)" \
    "BLOCK   DUP-02 clones: a.rs ~ b.rs: 1 clone(s), 10 lines (first at a.rs:3) (DUP-02 is open, but this instance is new)" \
    "BLOCK   E-18 perception-sync: web/public/perception/report.json: tools/perception/sync_web.py --check failed: check: 1 problem(s) (new finding)" \
    "BLOCK   M-11 humans-sync: web/public/humans/manifest.json: tools/humans/sync_web.py --check failed: check: 1 problem(s) (new finding)" \
    "CONFIG  docs/audit/2026-11-12/open.json: X-01 is not a ledger id" > "$t/lines-now.txt"
  [ "$(step_lines gate-integrity < "$t/lines-now.txt" | wc -l)" = 3 ] || fail "gate-integrity's lines: not every non-sync line"
  [ "$(step_lines humans-sync < "$t/lines-now.txt" | wc -l)" = 1 ] && [ -z "$(step_lines devices-sync < "$t/lines-now.txt")" ] \
    || fail "a sync step's lines are not exactly its own"
  ! step_new_blocks gate-integrity "$t/lines-now.txt" "$t/lines-head.txt" > "$t/step.out" && grep -q "adds 2" "$t/step.out" \
    || fail "gate-integrity passed with a new clones block and a CONFIG line"
  ! step_new_blocks humans-sync "$t/lines-now.txt" "$t/lines-head.txt" > "$t/step.out" && grep -q "^humans-sync: the patched tree's published copy" "$t/step.out" \
    || fail "humans-sync passed with a new block, or without saying what to do"
  step_new_blocks perception-sync "$t/lines-now.txt" "$t/lines-head.txt" > "$t/step.out" && grep -q "HEAD already blocks on 1 line(s); this patch adds 0" "$t/step.out" \
    || fail "perception-sync failed on a block already on HEAD"
  step_new_blocks devices-sync "$t/lines-now.txt" "$t/lines-head.txt" > /dev/null || fail "devices-sync failed with no line at all"
  # The real perception and devices syncs, through this checkout's real gate.sh and sync tools, on a
  # scratch copy of what they read (never the real web/public): an untouched copy has no sync block;
  # a source edit without its regenerated output fails the step and names the output; the same edit
  # with it passes. (humans-sync reads 61 MB and the git history: the stand-in lines above and
  # tools/humans/test_sync_web.py cover its step.) Then, on the same copy: fixtures-check by name
  # (a fixture changed under its manifest fails it), and a ratchet that crashes (the copy's own gate
  # and check.py, the crash planted there) fails gate-integrity, where its BLOCK lines alone said nothing.
  st="$t/sync"
  mkdir -p "$st/tree/web"
  cp -rT "$ROOT/tools" "$st/tree/tools"
  git -C "$top" archive HEAD docs/audit/2026-11-12 ':(glob)docs/results/perception_v2*' perception/models \
    perception/runs/urfall_trace_int8.jsonl web/src/data/contract/generated/perceptionScoresNote.json \
    web/public/perception docs/devices code/crates/vigil-supervisor/plans/rcu.json web/public/devices fixtures \
    | tar -x -C "$st/tree" || fail "could not copy the sync tools' sources from HEAD into $st/tree"
  sync_run() { ( TREE="$st/tree"; SHADOW="$t/view/node_modules"; GATE_HOME="$st/gate"; GATE_ONLY="perception-sync,devices-sync"; gate_blocks ); }
  regen() { "$PY" "$st/tree/tools/$1/sync_web.py" >> "$t/sync-regen.log" 2>&1 || fail "tools/$1/sync_web.py could not write its output on a scratch copy of HEAD's sources (see $t/sync-regen.log)"; }
  : > "$t/sync-regen.log"
  regen perception; regen devices     # HEAD's own copies may be stale: start from consistent ones
  sync_run > "$t/sync-base.txt" || fail "the gate did not run the sync steps on the scratch copy"
  [ -z "$(step_lines perception-sync < "$t/sync-base.txt")$(step_lines devices-sync < "$t/sync-base.txt")" ] \
    || fail "an untouched copy has a sync block: $(cat "$t/sync-base.txt")"
  for case in "perception perception-sync perception/models/perception_eval.json web/public/perception/report.json" \
              "devices devices-sync docs/devices/ecall_coverage.json web/public/devices/ecall_coverage.json"; do
    read -r tool s src out <<<"$case"
    sed -i '1s/^{/{ /' "$st/tree/$src"     # the same JSON, other bytes
    sync_run > "$t/sync-now.txt" || fail "the gate did not run $s on the scratch copy"
    ! step_new_blocks "$s" "$t/sync-now.txt" "$t/sync-base.txt" > "$t/step.out" && grep -q "$out" "$t/step.out" \
      || fail "$s passed with $src edited and $out not regenerated"
    if [ "$s" = perception-sync ]; then
      step_new_blocks devices-sync "$t/sync-now.txt" "$t/sync-base.txt" > /dev/null || fail "a perception source edit failed devices-sync"
    fi
    regen "$tool"
    sync_run > "$t/sync-now.txt" || fail "the gate did not run $s on the scratch copy"
    step_new_blocks "$s" "$t/sync-now.txt" "$t/sync-base.txt" > /dev/null || fail "$s failed with $out regenerated"
  done
  by_name() { ( TREE="$st/tree"; SHADOW="$t/view/node_modules"; STEPS_HOME="$st/gate-steps"; gate_by_name "$1" ); }
  by_name fixtures-check > "$t/fixtures-check.log" || fail "fixtures-check failed on HEAD's fixtures (see $t/fixtures-check.log)"
  printf ' ' >> "$st/tree/fixtures/wing/layout.json"
  ! by_name fixtures-check > "$t/fixtures-check.log" && grep -q 'fixtures/wing/layout.json: sha256 is ' "$t/fixtures-check.log" \
    || fail "fixtures-check passed a fixture changed under its manifest (see $t/fixtures-check.log)"
  git -C "$top" archive HEAD fixtures/wing/layout.json | tar -x -C "$st/tree"
  # t2-window by name: the tree's own tests (tools/checkpoint); a broken one fails the step.
  by_name t2-window > "$t/t2-window.log" || fail "t2-window failed on this checkout's tools/checkpoint (see $t/t2-window.log)"
  sed -i 's/^    def test_days_join_at_midnight(self):$/&\n        self.fail("B50 planted fault: a broken t2_window test")/' "$st/tree/tools/checkpoint/test_t2_window.py"
  ! by_name t2-window > "$t/t2-window.log" && grep -q '^  FAIL  t2-window ' "$t/t2-window.log" \
    && grep -rqF 'B50 planted fault: a broken t2_window test' "$st/gate-steps/runs" \
    || fail "t2-window passed with a broken test (see $t/t2-window.log)"
  cp "$ROOT/tools/checkpoint/test_t2_window.py" "$st/tree/tools/checkpoint/test_t2_window.py"
  sed -i 's/^def cmd_ratchet(args) -> int:$/&\n    raise SystemExit("planted: the ratchet crashed")/' "$st/tree/tools/provenance/check.py"
  ( TREE="$st/tree"; SHADOW="$t/view/node_modules"; GATE_HOME="$st/gate"; GATE_ONLY="perception-sync,devices-sync"; \
    GATE_SH="$st/tree/tools/gate.sh"; GATE_FAILED="$t/gate-failed.txt"; gate_blocks > "$t/sync-crash.txt" ) \
    || fail "the gate did not run with the planted ratchet crash"
  [ -z "$(cat "$t/sync-crash.txt")" ] && grep -q '^ratchet: did not finish (FAIL  ratchet (planted: the ratchet crashed)' "$t/gate-failed.txt" \
    || fail "a crashed ratchet did not fail gate-integrity: $(cat "$t/gate-failed.txt")"
  cp "$ROOT/tools/provenance/check.py" "$st/tree/tools/provenance/check.py"
  # node_modules: one is found, and every step links this scratch's own view of it.
  node_modules > /dev/null || fail "no checkout of this repository has web/node_modules (npm ci in web/)"
  g checkout -q README.md   # leave the self-test repository clean
  echo "check: OK"
  exit 0
fi

tmpdir_guard   # first: before the patches are read, the lock taken, the tree made or anything built
[ ${#patches[@]} -gt 0 ] || fail "give the patch file(s) (see --help)"
MODULES="$(node_modules)" || fail "no web/node_modules in $ROOT or any checkout of this repository (npm ci in web/)"
[ "$MODULES" = "$(readlink -f "$ROOT/web/node_modules")" ] || echo "gate: using node_modules from $MODULES"
# This scratch's own node_modules view (#190): the tree's web/node_modules links to it, so every
# TypeScript buildinfo and vite and vitest cache is this scratch's, never the shared checkout's or
# another verify's. One per source node_modules, so two sources never mix.
SHADOW="$SCRATCH/web-shadow-$(printf '%s' "$MODULES" | sha256sum | cut -c1-12)/node_modules"
for p in "${patches[@]}"; do [ -f "$p" ] || fail "no such patch: $p"; done

mkdir -p "$SCRATCH/logs"
exec 9>"$SCRATCH/lock"
flock 9
web_shadow "$MODULES" "$SHADOW" || fail "could not make this scratch's node_modules view $SHADOW"

sha=$(git -C "$ROOT" rev-parse --short HEAD)
refresh_tree

# HEAD's own blocks, computed once per HEAD (and gate steps) before the patch is applied: a patch
# fails a gate step only on blocks it adds, so a block already on HEAD never fails everyone's verify.
if [ "$gate_on" = 1 ]; then
  base_blocks="$SCRATCH/gate-baseline/$(git -C "$ROOT" rev-parse HEAD).txt"
  if ! baseline_current "$base_blocks"; then
    mkdir -p "$SCRATCH/gate-baseline"
    write_baseline "$base_blocks" || fail "the gate did not run on HEAD $sha (above): no baseline to compare the patch with"
  fi
fi
# HEAD's own output of the steps compared with it (strays, safety), once per HEAD and gate definition.
if [ "$cargo_on" = 1 ]; then
  export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
  HEAD_STEPS="$SCRATCH/head-steps/$(git -C "$ROOT" rev-parse HEAD)-$(sha256sum < "$GATE_SH" | cut -c1-12)"
  for s in "${HEAD_COMPARED[@]}"; do [ -f "$HEAD_STEPS/$s.status" ] || head_step "$s"; done
  echo "verify_patch: HEAD's own $(IFS=,; echo "${HEAD_COMPARED[*]}") to compare with: $HEAD_STEPS ($(for s in "${HEAD_COMPARED[@]}"; do printf '%s %s; ' "$s" "$(cat "$HEAD_STEPS/$s.status")"; done))"
fi

for p in "${patches[@]}"; do
  p="$(cd "$(dirname "$p")" && pwd)/$(basename "$p")"
  git -C "$TREE" apply --check "$p" || fail "$p does not apply to HEAD $sha"
  git -C "$TREE" apply "$p"
  applied+=("$p")
done
echo "verify_patch: HEAD $sha + ${patches[*]}"

LOG="$SCRATCH/logs/$sha-$(date +%H%M%S)"
mkdir -p "$LOG"
status=0
step() {
  local name="$1"; shift
  # 9>&-: no step (cargo, vite, a gate and its servers) inherits the scratch lock, so a
  # child that outlives the run can never hold it.
  if "$@" > "$LOG/$name.log" 2>&1 9>&-; then echo "  ok    $name"; else echo "  FAIL  $name (log: $LOG/$name.log)"; tail -20 "$LOG/$name.log"; status=1; fi
}

if [ "$cargo_on" = 1 ]; then
  export CARGO_TARGET_DIR="$SCRATCH/build" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
  step cargo-check bash -c "cd '$TREE/code' && '$CARGO' check --workspace --all-targets"
  # --no-fail-fast: every test binary runs, so the log lists every failure. A patch is judged
  # against HEAD's own failures; stopping at the first failing binary hides the rest (seen
  # 2026-11-13: one missing-recording failure in vigil-optics hid every later crate's tests).
  if [ ${#test_pkgs[@]} -gt 0 ]; then
    args=(); for p in "${test_pkgs[@]}"; do args+=(-p "$p"); done
    step cargo-test bash -c "cd '$TREE/code' && '$CARGO' test --release --no-fail-fast ${args[*]}"
  else
    step cargo-test bash -c "cd '$TREE/code' && '$CARGO' test --release --no-fail-fast --workspace"
  fi
  # The product crates as they ship: cargo resolves features per invocation, so the step above
  # (with vigil-wing or vigil-world in it) built them with the simulator's sim-checkpoint. This is
  # their own invocation, without anything that turns it on; the feature firewall (DEP-02) first
  # asserts, on the same -p set, that it is off.
  if [ ${#shipped_pkgs[@]} -gt 0 ]; then
    sargs=(); for p in "${shipped_pkgs[@]}"; do sargs+=(-p "$p"); done
    step cargo-test-shipped bash -c "'$PY' '$ROOT/tools/provenance/feature_firewall.py' --cargo '$CARGO' --manifest '$TREE/code/Cargo.toml' ${sargs[*]} && cd '$TREE/code' && '$CARGO' test --release --no-fail-fast ${sargs[*]}"
  fi
  # The generated contract files against a fresh export into a temporary directory (the gate's
  # ts-sync, M-15): a patch that changes a contract type and not its TS fails here. Release, so it
  # reuses the cargo-test step's build.
  step ts-sync "$PY" "$ROOT/tools/contract/ts_sync.py" --check --release --cargo "$CARGO" --root "$TREE"
  # The gate's checks LANDING ran by hand (#185), by name through $GATE_SH, with this scratch's cargo
  # build dir: fixtures.py's tests (they build vigil_manifest_check); the stray check, on the patched
  # tree's index, and the web export against a fresh write, each against HEAD's own lines; the safety
  # tools' checks, against HEAD's own output.
  step fixtures-tests gate_by_name fixtures-tests
  step robot-files-strays strays_step
  step robot-files-web lines_step robot-files-web
  step safety-link head_compared safety-link
  step safety-check head_compared safety-check
fi

if [ "$web" = yes ] || { [ "$web" = auto ] && touches_web "${patches[@]}"; }; then
  ln -sfn "$SHADOW" "$TREE/web/node_modules"
  # --force: tsc -b never takes a project as up to date from a buildinfo (#190). web/'s projects are
  # not incremental, so today it checks them all anyway (their outputs never exist: noEmit); --force
  # keeps that so should one turn incremental, when a buildinfo newer than every source would pass it.
  step web-typecheck bash -c "cd '$TREE/web' && npx tsc -b --force"
  step web-test bash -c ". '$TREE/tools/gate_env.sh' && cd '$TREE/web' && npx vitest run"
  step web-lint bash -c "cd '$TREE/web' && npx eslint . --max-warnings=0"
  step web-build bash -c "cd '$TREE/web' && npx vite build"
  # The deploy's size budget on this build, measured as the deploy gate measures it: an area
  # pushed past its budget blocks every deploy, so it fails here, before the commit, not at the
  # next deploy. A HEAD already over a budget fails every web patch here until the row is
  # raised in docs/DEPLOY_BUDGET.md or the area shrinks (the gate's own rule).
  if [ "$gate_on" = 1 ]; then
    # --work in this run's own log dir: a fresh stage every run (a reused one keeps crates
    # that have left the function's closure and over-counts), kept as evidence of what was measured.
    step deploy-size "$PY" "$ROOT/tools/deploy_budget/budget.py" --tree "$TREE" --site "$TREE/web/dist" --work "$LOG/deploy-size"
  fi
fi

# The gate's id-tagged integrity checks, its cheap sync checks and the ratchet (provenance of
# published files, README crate rows, unreachable modules, site map, duplicates; published copies
# against their sync tools): a patch that passes the builds can still block every deploy here.
# One run of $GATE_SH on the patched tree, in this scratch's own gate dir (so it never shares a
# lock with another gate), gives the lines of every gate step: gate-integrity, then one step per
# sync check. A gate step of that run that failed or did not run fails its verify step too
# (gate-failed.txt). The gate's lines are kept in the log dir (gate-lines.txt, gate-lines.err).
gate_step() {
  local rc=0
  [ "$gate_status" = 0 ] || { echo "verify_patch: the gate did not run:"; cat "$LOG/gate-lines.err"; return 1; }
  step_new_blocks "$1" "$LOG/gate-lines.txt" "$base_blocks" || rc=1
  if [ -n "$(own_failed "$1" < "$GATE_FAILED")" ]; then
    own_failed "$1" < "$GATE_FAILED" | sed 's/^/gate step /'
    rc=1
  fi
  return "$rc"
}
# Every browser the patched tree's gate, verify and deploy scripts can start uses
# --gl swiftshader, never the shared GPU (tools/browsers/gl_guard.py; under a second, no builds).
step browser-gl "$PY" "$ROOT/tools/browsers/gl_guard.py" --root "$TREE"
# The gate's landing-tests, as the gate runs it at every level: the expected-failures tool's cases and
# the patched tree's docs/landing/expected_failures.txt (it parses, states the rule, its ledger ids
# exist). Open entries are allowed here; only the deploy gate's landing-empty refuses them. Then the
# same file by this checkout's tool, which a patch's own tool cannot pass.
step landing-tests python3 -I "$TREE/tools/landing/expected_failures.py" --check
# The gate's t2-window (T2's window rule's own tests, the tree's), by name.
step t2-window gate_by_name t2-window
step landing-validate python3 -I "$ROOT/tools/landing/expected_failures.py" --validate "$TREE/docs/landing/expected_failures.txt" --root "$TREE"
# The gate's fixtures-check (fixtures/manifest.json against fixtures/) and integrity-tests (the check
# package's own tests, the tree's: it tests the patched tools themselves), by name.
step fixtures-check gate_by_name fixtures-check
step integrity-tests gate_by_name integrity-tests
# The gate's layout-tests (the layout probe on its fixture site, the tree's: a planted clipped page
# must fail, a clean one pass; a browser in SwiftShader, under a minute), by name.
step layout-tests gate_by_name layout-tests
if [ "$gate_on" = 1 ]; then
  gate_status=0
  GATE_FAILED="$LOG/gate-failed.txt"
  gate_blocks > "$LOG/gate-lines.txt" 2> "$LOG/gate-lines.err" 9>&- || gate_status=$?
  step gate-integrity gate_step gate-integrity
  for s in "${SYNC_STEPS[@]}"; do step "$s" gate_step "$s"; done
  echo "  skip  $NOT_AT_VERIFY"
fi

[ "$status" = 0 ] && echo "verify_patch: PASS" || echo "verify_patch: FAIL"
exit "$status"
