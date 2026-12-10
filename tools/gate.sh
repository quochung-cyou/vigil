#!/usr/bin/env bash
# The gate: checks on a clean copy of HEAD, then the ratchet over the id-tagged findings.
#
#   tools/gate.sh [--deploy]      the deploy gate (tools/deploy_web.sh --head runs it; a few
#                                 minutes): web typecheck, tests and lint; cargo check of the
#                                 workspace; the generators' cheap --checks and regeneration
#                                 diffs (debug builds); every id-tagged check; the ratchet
#   tools/gate.sh --full          everything: also cargo test --release --workspace, the audit
#                                 Rust tests, the breathing sweep, the safety scenarios
#                                 (vigil_safety_check) and the stream decode with its spot
#                                 re-render (--check --full --spot). Run after merges; does
#                                 not block deploys
#   tools/gate.sh --nightly       --full plus the slow story checks (the 24 h day, the wing night)
#   tools/gate.sh --tree DIR      run on a tree already prepared, e.g. tools/verify_patch.sh's
#                                 code/target-verify/tree after it applied a patch. The checks
#                                 that judge its data (integrity, clones, the ratchet, the sync
#                                 checks, fixtures-check) are this checkout's own tools, run on
#                                 DIR (HEAD's, in a landing's export: a patch never judges itself)
#   tools/gate.sh --only a,b      run only these steps (for working on one check)
#   tools/gate.sh --prune-open    run the id-tagged steps on HEAD, then rewrite this checkout's
#                                 open.json without the instances that pass now (commit it)
#   tools/gate.sh --check         self-test: syntax, the check package's unit tests, open.json,
#                                 and every browser these scripts start on --gl swiftshader
#
# By default it runs on HEAD only, the way tools/verify_patch.sh does: a detached git
# worktree reset to HEAD and cleaned, so other people's uncommitted edits can neither
# pass nor fail it, and cargo's and tsc's caches stay valid between runs. Independent
# steps run in parallel chains (web, lint, Rust, Python, the claims probe and the layout probe).
# A step that is not id-tagged (typecheck, tests, lint, cargo, a --check self-test)
# blocks on any failure. Id-tagged findings (tools/provenance/check.py) go through the
# ratchet: only new failures block (instances not in docs/audit/2026-11-12/open.json);
# known instances that pass now are reported as resolved and never block
# (--prune-open drops them from open.json).
#
# Scratch: code/target-gate/ (gitignored): tree/ (HEAD), build/ (cargo; build-tree-<hash>/ for
# each --tree), runs/<sha>-<n>/ (logs). One run at a time per scratch dir: the gate runs under
# `flock -o`, so no process it starts (a preview server, a browser, a git daemon) inherits the
# lock or can hold it after the gate ends. Servers take free ports, so gates in different
# scratch dirs can run at once. Exit status 0 = pass.

set -uo pipefail
ARGS=("$@")

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GATE="${GATE_DIR:-$ROOT/code/target-gate}"
TREE="$GATE/tree"
tree_arg=""
NODE_BIN="${NODE_BIN:-$HOME/tools/node-v24.22.2-linux-x64/bin}"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
PY="${GATE_PYTHON:-$HOME/tools/venvs/vigil-perception/bin/python}"
MUJOCO_PY="${MUJOCO_PYTHON:-$HOME/tools/venvs/mujoco/bin/python}"
FFMPEG="${FFMPEG:-$HOME/tools/ffmpeg/ffmpeg-7.0.2}"
OPEN_JSON="docs/audit/2026-11-12/open.json"
export PATH="$NODE_BIN:$PATH"
export CARGO_TARGET_DIR="${GATE_TARGET_DIR:-$GATE/build}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
export PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$HOME/tools/playwright-browsers}"
# The environment shared with verify_patch.sh and deploy_web.sh (VIGIL_BROWSER_GL=swiftshader:
# every browser the gate starts stays off the shared GPU).
. "$ROOT/tools/gate_env.sh"

level=deploy
only=""
check=0
prune=0
while [ $# -gt 0 ]; do
  case "$1" in
    --deploy) level=deploy ;;
    --full) level=full ;;
    --nightly) level=nightly ;;
    --check) check=1 ;;
    --only) only="${2:?--only needs step names}"; shift ;;
    --tree) tree_arg="${2:?--tree needs a directory}"; shift ;;
    --prune-open) prune=1 ;;
    -h|--help) sed -n '2,34p' "$0"; exit 0 ;;
    *) echo "usage: $0 [--deploy|--full|--nightly] [--tree DIR] [--only a,b] [--prune-open] | --check" >&2; exit 2 ;;
  esac
  shift
done
# Pruning needs only the steps whose findings carry ledger ids.
[ "$prune" = 1 ] && [ -z "$only" ] && only="audit-tests,integrity,clones,claims,layout,evidence-sync,perception-sync,humans-sync,devices-sync,ts-sync"
full() { [ "$level" = full ] || [ "$level" = nightly ]; }

fail() { echo "gate: ERROR: $*" >&2; exit 1; }

if [ "$check" = 1 ]; then
  bash -n "$0" || fail "syntax"
  [ -x "$NODE_BIN/node" ] || fail "node not found at $NODE_BIN"
  [ -x "$CARGO" ] || fail "cargo not found at $CARGO"
  [ -x "$PY" ] || fail "python not found at $PY"
  flock -o -n "$0" true || fail "flock with -o (util-linux) is needed for the gate's lock"
  "$PY" "$ROOT/tools/provenance/check.py" --check || fail "check package self-test"
  "$PY" "$ROOT/tools/deploy_budget/budget.py" --check > /dev/null 2>&1 || fail "deploy size budget self-test (tools/deploy_budget/budget.py --check)"
  "$PY" "$ROOT/tools/browsers/gl_guard.py" --check --root "$ROOT" || fail "a gate, verify or deploy browser without --gl swiftshader (tools/browsers/gl_guard.py --check)"
  "$PY" "$ROOT/tools/provenance/check.py" ratchet --open "$ROOT/$OPEN_JSON" --root "$ROOT" \
    "$ROOT/tools/provenance/empty_results.json" > /dev/null || fail "$OPEN_JSON does not load (run the ratchet for details)"
  # landing-empty runs at the deploy level only; the expected-failures file checks run at every level.
  [ "$(grep -B1 '^    step landing-empty ' "$0" | head -1)" = '  if [ "$level" = deploy ]; then' ] \
    || fail "the landing-empty step runs at a level other than the deploy gate's"
  [ "$(grep -c '^  step landing-tests ' "$0")" = 1 ] || fail "no landing-tests step at every level"
  python3 -I "$ROOT/tools/landing/expected_failures.py" --validate "$ROOT/docs/landing/expected_failures.txt" --root "$ROOT" > /dev/null \
    || fail "docs/landing/expected_failures.txt is not valid (tools/landing/expected_failures.py --validate)"
  echo "gate check: OK"
  exit 0
fi

mkdir -p "$GATE/runs"
# One run at a time: re-run this script under flock, which holds the lock for exactly the
# script's lifetime; -o keeps the lock's descriptor out of every child.
if [ "${GATE_LOCK_HELD:-}" != "$GATE" ]; then
  GATE_LOCK_HELD="$GATE" exec flock -o "$GATE/lock" "$0" "${ARGS[@]}"
fi
unset GATE_LOCK_HELD

# HEAD in a detached worktree, reset and cleaned (as tools/verify_patch.sh does), or the
# tree given with --tree (used as it is).
if [ -n "$tree_arg" ]; then
  TREE="$(cd "$tree_arg" && pwd)" || fail "no tree $tree_arg"
  sha="$(git -C "$TREE" rev-parse --short HEAD 2>/dev/null || echo tree)+tree"
  # Its own cargo build dir: cargo judges freshness by file times under workspace-relative
  # paths, so a build dir shared with another tree can run a binary built from that tree.
  [ -n "${GATE_TARGET_DIR:-}" ] || export CARGO_TARGET_DIR="$GATE/build-tree-$(printf '%s' "$TREE" | sha256sum | cut -c1-12)"
  # The tools that judge the tree's data are this checkout's own (HEAD's, when a landing verifies a
  # patch from its HEAD export), never the tree's: a patch cannot weaken the check that judges it.
  CHECKS="$ROOT"
else
  sha=$(git -C "$ROOT" rev-parse --short HEAD) || fail "not a git checkout"
  full_sha=$(git -C "$ROOT" rev-parse HEAD)
  [ -e "$TREE/.git" ] || git -C "$ROOT" worktree add -q --detach "$TREE" "$full_sha" || fail "worktree add"
  git -C "$TREE" checkout -q --detach "$full_sha" && git -C "$TREE" reset -q --hard "$full_sha" \
    && git -C "$TREE" clean -q -fdx -e /web/node_modules || fail "could not reset $TREE to HEAD"
  # The deploy gate: HEAD's own tools, from its clean copy (other people's edits never judge it).
  CHECKS="$TREE"
fi
# The node_modules the web steps use (#190): a caller's own view (tools/gate_env.sh web_shadow, as
# tools/verify_patch.sh gives its tree) as given; else this gate dir's own view of the checkout's
# real node_modules (resolved: the tree may be this checkout itself, or its link may already point
# there; a link onto itself would hide every package), so its TypeScript buildinfo and vite and
# vitest caches are its own, never another run's; a tree with a node_modules directory of its own
# (this checkout itself) uses that as it is.
nm_src="$(readlink -f "${GATE_NODE_MODULES:-$ROOT/web/node_modules}")"
[ -d "$nm_src/.bin" ] || fail "no node_modules at $nm_src (npm ci in web/, or set GATE_NODE_MODULES)"
if [ -d "$TREE/web/node_modules" ] && [ ! -L "$TREE/web/node_modules" ]; then
  modules="$TREE/web/node_modules"
elif [ -e "$nm_src/.vigil-shadow" ]; then
  modules="$nm_src"
else
  modules="$(realpath -m "$GATE")/web-shadow-$(printf '%s' "$nm_src" | sha256sum | cut -c1-12)/node_modules"
  web_shadow "$nm_src" "$modules" || fail "could not make this gate's node_modules view $modules"
fi
[ "$(readlink -f "$TREE/web/node_modules")" = "$(readlink -f "$modules")" ] || ln -sfn "$modules" "$TREE/web/node_modules"
n=1
while [ -e "$GATE/runs/$sha-$n" ]; do n=$((n + 1)); done
RUN="$GATE/runs/$sha-$n"
mkdir -p "$RUN"
: > "$RUN/summary.txt"
: > "$RUN/results.list"
echo "gate: $sha ($level) in $TREE, logs in $RUN"
started=$SECONDS

want() { [ -z "$only" ] || [[ ",$only," == *",$1,"* ]]; }

# Steps record their outcome in files, so chains can run them in parallel.
step() {
  local name="$1"; shift
  want "$name" || return 0
  local t0=$SECONDS
  if "$@" > "$RUN/$name.log" 2>&1; then
    echo "ok    $name ($((SECONDS - t0)) s)" >> "$RUN/summary.txt"
  else
    echo "FAIL  $name ($((SECONDS - t0)) s, log: $RUN/$name.log)" >> "$RUN/summary.txt"
    echo "$name" >> "$RUN/failed.list"
  fi
}

# A step whose output is id-tagged findings: never blocks by itself; the ratchet decides.
findings() {
  local name="$1"; shift
  want "$name" || return 0
  local t0=$SECONDS
  if "$@" > "$RUN/$name.log" 2>&1; then
    echo "ran   $name ($((SECONDS - t0)) s)" >> "$RUN/summary.txt"
    echo "$RUN/$name.json" >> "$RUN/results.list"
  else
    echo "FAIL  $name could not run (log: $RUN/$name.log)" >> "$RUN/summary.txt"
    echo "$name" >> "$RUN/failed.list"
  fi
}

in_web() { (cd "$TREE/web" && "$@"); }
in_code() { (cd "$TREE/code" && "$@"); }
# Debug builds for the deploy gate's generator checks (cargo check shares their artefacts);
# release where the work is heavy (the --full level).
cargo_bin() { local pkg="$1" bin="$2"; shift 2; in_code "$CARGO" run -q -p "$pkg" --bin "$bin" -- "$@"; }
cargo_bin_release() { local pkg="$1" bin="$2"; shift 2; in_code "$CARGO" run --release -q -p "$pkg" --bin "$bin" -- "$@"; }

# Every published camera stream (renders/stream/<recording id>/, as web/src/data/home/apartments.ts
# names them) against its recording's site copy (recordings/<id>.json.gz) and that copy's entry in
# recordings/manifest.json: `"$@" --recording .. --site-files .. --stream --out .. --check`, the
# command `"$@"` (a cargo_bin* call with its own flags). Fails when none is published.
stream_check() {
  local d id n=0
  for d in "$TREE"/web/public/renders/stream/*/; do
    [ -f "$d/stream.json" ] || continue
    id=$(basename "$d")
    n=$((n + 1))
    "$@" --recording "../web/public/recordings/$id.json.gz" --site-files ../web/public/recordings/manifest.json \
      --stream --out "../web/public/renders/stream/$id" --check || return 1
  done
  [ "$n" -gt 0 ] || { echo "no camera stream under web/public/renders/stream/*/"; return 1; }
  echo "$n camera streams checked"
}

# The sync tools' --check: published copies vs their sources, as id-tagged findings, since a
# source can move on (a later commit) before its evidence can be regenerated (a new HIL run).
wrapped() {
  local name="$1" id="$2" map="$3"; shift 3
  findings "$name" "$PY" "$TREE/tools/provenance/check.py" wrap --name "$name" --id "$id" --id-map "$map" \
    --cwd "$TREE" --out "$RUN/$name.json" -- "$@"
}
# The cheap sync checks the same way, but with $CHECKS' own sync tool and wrap, on the tree's data
# (--root): `synced NAME ID TOOL PYTHON`. --label keeps each finding's message the one the tool's
# own path gives ("tools/<x>/sync_web.py --check failed: ..."), whichever copy of the tool ran.
synced() {
  local name="$1" id="$2" tool="$3" py="$4"
  findings "$name" "$PY" "$CHECKS/tools/provenance/check.py" wrap --name "$name" --id "$id" --id-map "" \
    --label "$tool --check" --cwd "$TREE" --out "$RUN/$name.json" -- "$py" "$CHECKS/$tool" --check --root "$TREE"
}

web_chain() {
  # --force: tsc -b never takes a project as up to date from a buildinfo (#190). web/'s projects are
  # not incremental, so today it checks them all anyway (noEmit: their outputs never exist); --force
  # keeps that so should one turn incremental, when a buildinfo newer than every source would pass it.
  step typecheck in_web npx tsc -b --force
  step web-tests in_web npx vitest run
  findings audit-tests bash -c "cd '$TREE/web' && npx vitest run --config vitest.audit.config.ts --reporter=json --outputFile='$RUN/vitest-audit.json'; '$PY' '$TREE/tools/provenance/check.py' vitest --json '$RUN/vitest-audit.json' --out '$RUN/audit-tests.json'"
}

lint_chain() {
  # The typed lint is the deploy gate's long pole: worker threads take it from 185 s to 103 s alone.
  step lint in_web npx eslint . --max-warnings=0 --concurrency auto
}

probe_chain() {
  # The page probe needs a production build of its own (the deploy builds again from HEAD).
  findings claims bash -c "cd '$TREE/web' && npx vite build --outDir '$RUN/dist' > '$RUN/claims-build.log' 2>&1 && node tools/probe_claims.mjs --gl swiftshader --dist '$RUN/dist' --root '$TREE' --out '$RUN/claims.json'"
  # What the deploy would upload (that build, plus the function's sources when deploy_web.sh
  # stages them) against Vercel's Hobby limits and the area budgets of docs/DEPLOY_BUDGET.md.
  step deploy-size bash -c "{ [ -f '$RUN/dist/index.html' ] || (cd '$TREE/web' && npx vite build --outDir '$RUN/dist' > '$RUN/deploy-size-build.log' 2>&1); } \
    && '$PY' '$TREE/tools/deploy_budget/budget.py' --tree '$TREE' --site '$RUN/dist' --work '$RUN/deploy-size'"
}

layout_chain() {
  # The layout probe's own test: the probe itself on its fixture site, where every planted kind of
  # clipped or overflowing text must be found and the clean page must give none (#228), and a page
  # that never says ready must not be measured (#265).
  step layout-tests in_web node tools/probe_layout.mjs --check --gl swiftshader
  # Text clipped, overflowing, squeezed or covered by another box, SVG text shortened, outside its
  # box or touching another, SVGs wider than their box, HTML text a script shortened, and boxes
  # that scroll down and also sideways or in too small a window (under a third of their content in
  # under 60 % of the viewport), on every page and each of the system page's levels (SITE-02), at
  # 1600 px, a phone's 390 px and the narrow end of each layout a page's own CSS switches to (the
  # rail's 600 px, the stage pages' 1064 px), and in each bubble and menu a page hides at rest,
  # opened one at a time (one that does not open is a finding, #259).
  # A page not ready within the probe's wait is loaded once more at twice it; still not ready, it
  # is not measured and the probe exits 1, so this step fails ("not ready after N ms: not
  # measured" in its log) and a deploy waits for a lighter load (#265).
  # Its own chain and build: it loads every page at two widths or more, so it would double the
  # claims chain's time.
  findings layout bash -c "cd '$TREE/web' && npx vite build --outDir '$RUN/layout-dist' > '$RUN/layout-build.log' 2>&1 \
    && node tools/probe_layout.mjs --gl swiftshader --dist '$RUN/layout-dist' --root '$TREE' --out '$RUN/layout.json'"
}

rust_chain() {
  step cargo-check in_code "$CARGO" check -q --workspace --all-targets
  # The web export's manifest too: written with no untracked files, and every inventory evidence
  # path it cites exists at this tree (export::manifest_findings; its test fails on a missing path).
  step robot-files cargo_bin vigil-hw vigil_robot_files --check --manifest "$TREE/web/public/hardware/manifest.json" --repo "$TREE"
  # No tracked file in web/public/hardware/ or hardware/robot/*.mjcf.xml that no hardware generator
  # writes (vigil_robot_files' outputs, the CAD builder's manifest), and every file those write
  # tracked (export::stray_findings; its own cases run first): a CAD file the CAD manifest no longer
  # lists, or a model --out no longer writes, blocks until it is removed; a file --out writes that
  # the commit lacks (a model or a table) blocks until it is added.
  step robot-files-strays cargo_bin vigil-hw vigil_robot_files --check --strays --repo "$TREE"
  # The safety controller's link self-test (vigil-safety-link --check: the CRC check value, and a
  # bumper stop through the encoded link on the design's configuration; it reads no file). Its stdout,
  # without cargo's, is kept as safety-link.out: tools/verify_patch.sh compares a patched tree's with HEAD's.
  step safety-link bash -o pipefail -c "cd '$TREE/code' && '$CARGO' run -q -p vigil-safety --bin vigil-safety-link -- --check | tee '$RUN/safety-link.out'"
  step robot-files-regen bash -c "d='$RUN/robot-files'; mkdir -p \"\$d\" && cd '$TREE/code' && '$CARGO' run -q -p vigil-hw --bin vigil_robot_files -- --out \"\$d\" && for f in \"\$d\"/*; do diff -q \"\$f\" '$TREE/hardware/robot/'\"\$(basename \"\$f\")\" || exit 1; done"
  # The web export against a fresh write from the documented --web-out inputs (the committed MuJoCo
  # and safety reports): robot.json and assembly.json byte for byte, the outputs the manifest records
  # for them, and the MuJoCo report run on the current MJCF. robot-files holds the manifest's inputs;
  # its commit, inputsCommitted, untrackedFiles and evidence are stamps and audit records, no fresh
  # write's. The binary robot-files built (debug), about 14 s.
  step robot-files-web cargo_bin vigil-hw vigil_robot_files --check --web-out "$TREE/web/public/hardware" \
    --mujoco "$TREE/hardware/robot/mujoco_checks.json" --safety "$TREE/hardware/robot/safety_checks.json" --repo "$TREE"
  # The published (web) camera streams against their recordings: sizes and sha256 of every web file.
  step stream stream_check cargo_bin vigil-optics vigil_render
  # The scene assets (assets/scene) against their manifest, sources and material values, and every
  # published layout's items placed and checked against their footprints (tools/scene, vigil-scene).
  step scene-assets bash -c "'$PY' '$TREE/tools/scene/publish.py' --check && cd '$TREE/code' && '$CARGO' run -q -p vigil-scene --bin vigil_scene -- check > '$RUN/scene-check.log'"
  # The E-Call firmware's portable C against the vectors vigil-ecall writes (vigil_ecall::vectors).
  step ecall-firmware env ECALL_FW_OUT="$RUN/ecall-fw" "$TREE/code/firmware/ecall/build.sh" --check
  if full; then
    # Release, as tools/verify_patch.sh: the perception tests run the INT8 model, far too slow in debug.
    step cargo-test in_code "$CARGO" test --release --workspace -q
    findings firewall-test bash -c "cd '$TREE/code' && '$CARGO' test --release --workspace -q --no-fail-fast -- --ignored audit_ > '$RUN/firewall-cargo.log' 2>&1; '$PY' '$TREE/tools/provenance/check.py' cargo --log '$RUN/firewall-cargo.log' --out '$RUN/firewall-test.json'"
    step breathing-sweep cargo_bin_release vigil-bench breathing_sweep --check
    # The safety scenarios (vigil_safety_check: the controller and the robot body through every scripted
    # hardware case; exit 1 if a rule fails). Release, without the workspace's dev-dependencies, so its
    # graph builds apart from cargo-test's (about 4 min cold). It reads no committed file. Its stdout
    # (safety-check.out) and its report (safety-check.json, which also has the limits) are what
    # tools/verify_patch.sh compares between a patched tree and HEAD.
    step safety-check bash -o pipefail -c "cd '$TREE/code' && '$CARGO' run --release -q -p vigil-world --bin vigil_safety_check -- --check --out '$RUN/safety-check.json' | tee '$RUN/safety-check.out'"
    # --full also decodes every published clip video (frame counts, grey IR): the clips are the
    # only rendition (vigil-stream/2 has no full archive). --spot renders frames of every clip
    # again on the CPU reference, from the plain recording the clips were rendered from
    # (fixtures/recordings/<recording id>.json.gz), and fails a clip further from them than the
    # encode's own error (vigil_optics::stream::spot): clips the code no longer renders.
    step stream-full stream_check cargo_bin_release vigil-optics vigil_render --ffmpeg "$FFMPEG" --full \
      --spot --sources ../fixtures/recordings --frames-dir "$RUN/stream-spot"
  fi
  if [ "$level" = nightly ]; then
    step day-story cargo_bin_release vigil-day vigil_day --check
    step wing-story cargo_bin_release vigil-wing vigil_wing_record --check
  fi
}

python_chain() {
  findings integrity "$PY" "$CHECKS/tools/provenance/check.py" run --root "$TREE" --out "$RUN/integrity.json"
  # Duplicate code (DUP-02): jscpd, pinned in web/package.json, over the app and the crates (TypeScript,
  # TSX, Rust), tests and generated or vendored code excluded; one finding per file pair, so a new
  # pair blocks. About a second.
  findings clones bash -c "cd '$TREE' && '$TREE/web/node_modules/.bin/jscpd' --min-tokens 100 --silent \
    --reporters json --output '$RUN/jscpd' --format typescript,tsx,rust \
    --ignore '**/*.test.*,**/contract/generated/**,**/third_party/**,**/node_modules/**,**/tests/**' \
    web/src code/crates && '$PY' '$CHECKS/tools/provenance/check.py' jscpd --report '$RUN/jscpd/jscpd-report.json' --out '$RUN/clones.json'"
  step integrity-tests "$PY" "$TREE/tools/provenance/check.py" --check
  # The landing's expected-failures diff of a verify run (tools/landing; stdlib only): its cases,
  # real verify logs under tools/landing/testdata, and the tree's docs/landing/expected_failures.txt
  # (it parses, states the rule, its ledger ids exist; entries are allowed: phase B adds them).
  step landing-tests python3 -I "$TREE/tools/landing/expected_failures.py" --check
  # The scratch tools' own tests (#258; stdlib and bash, no build; their fixtures in this run's own
  # TMPDIR): tools/scratch.py --check (leases, and every refusal and deletion of gc and adopt) and
  # tools/verify_slot.sh --check (slots, the start gate, a stub verify's hand-off, re-scored by
  # tools/landing/expected_failures.py).
  step scratch-tests bash -c "mkdir -p '$RUN/scratch-tmp' && TMPDIR='$RUN/scratch-tmp' python3 -I '$TREE/tools/scratch.py' --check"
  step verify-slot-tests bash -c "mkdir -p '$RUN/verify-slot-tmp' && TMPDIR='$RUN/verify-slot-tmp' bash '$TREE/tools/verify_slot.sh' --check"
  # T2's window rule's own tests (tools/checkpoint/t2_window.py --check: synthetic plans, the plan
  # check, and the window function's sha256 against t2_reference.json's). Under a second; its temporary
  # folders go in this run's own TMPDIR.
  step t2-window bash -c "mkdir -p '$RUN/t2-window-tmp' && TMPDIR='$RUN/t2-window-tmp' python3 -I '$TREE/tools/checkpoint/t2_window.py' --check"
  # The deploy gate only (not --full, --nightly or a verify's --only): no deploy while that file has
  # an open entry. A landing's phase B does not deploy; phase C's data step leaves the file empty.
  if [ "$level" = deploy ]; then
    step landing-empty python3 -I "$TREE/tools/landing/expected_failures.py" --require-empty "$TREE/docs/landing/expected_failures.txt"
  fi
  # fixtures.py's tests (CAREHOME): `add` through the contract's manifest reader (vigil_manifest_check,
  # built debug in the gate's build dir), and its port of vigil-contract's commissioning_refusal against
  # the contract's examples (commissioningRefusalCases.json, which the ts-sync step keeps fresh).
  step fixtures-tests "$PY" "$TREE/tools/fixtures/fixtures.py" --self-test
  # fixtures/manifest.json against the files under fixtures/ (each file's sha256 and size, every file
  # entered, every entry present; tools/fixtures/fixtures.py --check, about a second).
  step fixtures-check "$PY" "$CHECKS/tools/fixtures/fixtures.py" --check --root "$TREE"
  # Every browser the gate, verify and deploy scripts can start uses --gl swiftshader (the shared
  # GPU belongs to the user's jobs; tools/browsers/gl_guard.py, --report lists every launch).
  step browser-gl "$PY" "$TREE/tools/browsers/gl_guard.py" --root "$TREE"
  # The radar part builds and runs vigil_radar_config_json (debug, in the gate's build dir).
  wrapped evidence-sync D-19 "web/public/qnx=D-07,web/public/radar=D-19" "$PY" tools/web_evidence/sync.py --cargo "$CARGO" --check --root "$TREE"
  # The sync tools' unit tests. test_sync.RealRepository compares the real tree, which is what
  # the id-tagged evidence-sync step does through the ratchet, so it is not repeated here.
  step evidence-tests bash -c "cd '$TREE/tools/web_evidence' && '$PY' -m unittest -q test_sync.Parsers test_sync.Build test_sync.CrateTracking && '$PY' -m unittest discover -s '$TREE/tools/perception' -p 'test_*.py'"
  synced perception-sync E-18 tools/perception/sync_web.py "$PY"
  synced humans-sync M-11 tools/humans/sync_web.py python3
  synced devices-sync D-21 tools/devices/sync_web.py "$PY"
  # The generated contract files (web/src/data/contract/generated) against a fresh ts-rs and JSON
  # export into a temporary directory (M-15: a stale file, a missing one or a leftover blocks).
  wrapped ts-sync M-15 "" "$PY" tools/contract/ts_sync.py --check --cargo "$CARGO" --root "$TREE"
  step mjcf bash -c "cd '$TREE' && '$MUJOCO_PY' hardware/tools/mjcf_check.py --check"
}

web_chain &
lint_chain &
probe_chain &
layout_chain &
rust_chain &
python_chain &
wait

# ---- the ratchet ------------------------------------------------------------------------
mapfile -t results < "$RUN/results.list"
if [ ${#results[@]} -gt 0 ]; then
  if "$PY" "$CHECKS/tools/provenance/check.py" ratchet --open "$TREE/$OPEN_JSON" --root "$TREE" "${results[@]}" > "$RUN/ratchet.log" 2>&1; then
    echo "ok    ratchet ($(tail -1 "$RUN/ratchet.log"))" >> "$RUN/summary.txt"
  else
    echo "FAIL  ratchet ($(tail -1 "$RUN/ratchet.log"))" >> "$RUN/summary.txt"
    echo ratchet >> "$RUN/failed.list"
    grep -E "^(BLOCK|CONFIG)" "$RUN/ratchet.log" | head -40
  fi
  grep -E "^resolved" "$RUN/ratchet.log" | head -20
  if [ "$prune" = 1 ]; then
    "$PY" "$TREE/tools/provenance/check.py" prune --open "$ROOT/$OPEN_JSON" --root "$TREE" "${results[@]}" \
      || fail "prune failed"
  fi
fi

if [ -s "$RUN/failed.list" ]; then
  while read -r name; do
    [ -f "$RUN/$name.log" ] && { echo "---- $name (last lines)"; tail -12 "$RUN/$name.log"; }
  done < "$RUN/failed.list"
fi
echo "== gate summary (HEAD $sha, $level, $((SECONDS - started)) s)"
sed 's/^/  /' "$RUN/summary.txt"
if [ -s "$RUN/failed.list" ]; then echo "gate: BLOCKED"; exit 1; fi
echo "gate: PASS"
