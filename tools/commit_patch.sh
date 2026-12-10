#!/usr/bin/env bash
# Commit exactly the given verified patch(es) on top of HEAD, through a private
# index. Whatever anyone has staged in the shared index, and every unfinished
# edit in the working tree, stays out of the commit and is left untouched.
#
#   tools/commit_patch.sh [--3way] [--no-build-check] (-m message | -F file) patch...
#   tools/commit_patch.sh --check            self-test in a scratch repository
#
# Before HEAD moves, the new commit is built in its own scratch worktree
# (code/target-commitcheck/): cargo check --locked --workspace --all-targets when code/
# changed, tsc -b when web/ changed. A patch verified on an older HEAD can
# break on the new one even when it applies cleanly (a changed signature, a
# test another patch added); then nothing is committed and the log is shown.
# --no-build-check skips it (only for patches that touch neither).
#
# First of all, the message passes the trace check's rules (tools/provenance/trace_checks.py
# --message, LEAK-01), or nothing is committed: commit-tree runs no hook.
#
# --3way: a patch made on an older HEAD that no longer applies (one-line
# overlaps in Cargo.toml, Cargo.lock, lib.rs module lists) is merged three-way
# from the blobs it records; only clean merges are committed. Check that the
# workspace builds at the new HEAD afterwards.
#
# Afterwards the shared index entries for the patch's paths are moved to the new
# HEAD, so `git status` keeps showing only the work that is still uncommitted.
# Verify first with tools/verify_patch.sh.

set -euo pipefail

ROOT="${COMMIT_PATCH_REPO:-$(cd "$(dirname "$0")/.." && pwd)}"
fail() { echo "ERROR: $*" >&2; exit 1; }

msg=""
msgfile=""
patches=()
check=0
threeway=0
build_check=1
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
NODE_BIN="${NODE_BIN:-$HOME/tools/node-v24.22.2-linux-x64/bin}"
CHECK_DIR="${COMMIT_CHECK_DIR:-$ROOT/code/target-commitcheck}"
while [ $# -gt 0 ]; do
  case "$1" in
    --check) check=1 ;;
    --3way) threeway=1 ;;
    --no-build-check) build_check=0 ;;
    -m) msg="${2:?-m needs a message}"; shift ;;
    -F) msgfile="${2:?-F needs a file}"; shift ;;
    -h|--help) sed -n '2,22p' "$0"; exit 0 ;;
    *) patches+=("$1") ;;
  esac
  shift
done

# Build $commit in a detached scratch worktree of $repo. Only files that differ
# are rewritten, so cargo's and tsc's caches stay valid between runs.
build_commit() {
  local repo="$1" parent="$2" commit="$3" tree="$CHECK_DIR/head" log="$CHECK_DIR/logs" changed
  changed=$(git -C "$repo" diff --name-only --no-renames "$parent" "$commit")
  grep -qE '^(code|web)/' <<<"$changed" || return 0   # nothing to build
  mkdir -p "$log"
  [ -e "$tree/.git" ] || git -C "$repo" worktree add -q --detach "$tree" "$commit"
  # The scratch tree must be a worktree of this repository, or it cannot see the commit.
  [ "$(cd "$tree" && git rev-parse --path-format=absolute --git-common-dir)" = "$(git -C "$repo" rev-parse --path-format=absolute --git-common-dir)" ] \
    || { echo "build check: $tree is a worktree of another repository" >&2; return 1; }
  git -C "$tree" reset -q --hard
  git -C "$tree" clean -q -fdx -e /web/node_modules
  git -C "$tree" checkout -q --detach "$commit"
  git -C "$tree" reset -q --hard "$commit"
  if grep -q '^code/' <<<"$changed"; then
    if ! (cd "$tree/code" && CARGO_TARGET_DIR="$CHECK_DIR/build" "$CARGO" check --locked --workspace --all-targets) > "$log/cargo-check.log" 2>&1; then
      tail -30 "$log/cargo-check.log" >&2
      echo "build check: cargo check failed (log: $log/cargo-check.log)" >&2
      return 1
    fi
    echo "build check: cargo check ok" >&2
  fi
  if grep -q '^web/' <<<"$changed"; then
    [ -e "$tree/web/node_modules" ] || ln -sfn "$(readlink -f "$repo/web/node_modules")" "$tree/web/node_modules"
    if ! (cd "$tree/web" && PATH="$NODE_BIN:$PATH" npx tsc -b) > "$log/web-typecheck.log" 2>&1; then
      tail -30 "$log/web-typecheck.log" >&2
      echo "build check: web typecheck failed (log: $log/web-typecheck.log)" >&2
      return 1
    fi
    echo "build check: web typecheck ok" >&2
  fi
}

commit_patches() {
  local repo="$1" index="$2"; shift 2
  local parent tree commit
  parent=$(git -C "$repo" rev-parse HEAD)
  GIT_INDEX_FILE="$index" git -C "$repo" read-tree "$parent"
  for p in "$@"; do
    if GIT_INDEX_FILE="$index" git -C "$repo" apply --cached --check "$p" 2>/dev/null; then
      GIT_INDEX_FILE="$index" git -C "$repo" apply --cached "$p"
    elif [ "$threeway" = 1 ]; then
      # The patch records the blobs it was made against: merge it three-way.
      # With --cached, git refuses rather than leave a conflict, so only clean
      # merges get through. The result is a new combination: check HEAD builds.
      GIT_INDEX_FILE="$index" git -C "$repo" apply --cached --3way "$p" >&2 || fail "$p does not merge cleanly onto HEAD"
      echo "note: $p applied with a three-way merge" >&2
    else
      GIT_INDEX_FILE="$index" git -C "$repo" apply --cached --check "$p" || true
      fail "$p does not apply to HEAD (try --3way for a clean three-way merge)"
    fi
  done
  tree=$(GIT_INDEX_FILE="$index" git -C "$repo" write-tree)
  [ "$tree" != "$(git -C "$repo" rev-parse "$parent^{tree}")" ] || fail "the patch changes nothing"
  if [ -n "$msgfile" ]; then
    commit=$(git -C "$repo" commit-tree "$tree" -p "$parent" -F "$msgfile")
  else
    commit=$(printf '%s\n' "$msg" | git -C "$repo" commit-tree "$tree" -p "$parent" -F -)
  fi
  if [ "$build_check" = 1 ]; then
    build_commit "$repo" "$parent" "$commit" || fail "the new commit does not build; HEAD not moved"
  fi
  # Moves the branch only if HEAD is still the parent.
  git -C "$repo" update-ref -m "commit_patch" HEAD "$commit" "$parent"
  # Point the shared index at the new commit for exactly these paths (index only).
  mapfile -t paths < <(git -C "$repo" diff --name-only --no-renames "$parent" "$commit")
  [ ${#paths[@]} -eq 0 ] || git -C "$repo" reset -q "$commit" -- "${paths[@]}"
  echo "$commit"
}

# The message names neither the machine nor the tools a change was made with (LEAK-01): the trace
# check's rules (tools/provenance/trace_checks.py), here, since commit-tree runs no hook.
message_check() {
  local check="$(dirname "$0")/provenance/trace_checks.py"
  if [ -n "$msgfile" ]; then python3 -I "$check" --message "$msgfile"
  else printf '%s\n' "$msg" | python3 -I "$check" --message -; fi
}

if [ "$check" = 1 ]; then
  bash -n "$0" || fail "syntax"
  # #205: no git the self-test runs (its own, or commit_patches' on its scratch repository)
  # inherits a variable that sends git to another repository, work tree or index.
  . "$(dirname "$0")/provenance/git_env.sh" && vigil_git_own_repo || fail "tools/provenance/git_env.sh"
  t="$ROOT/code/target-verify/commit-selftest"
  mkdir -p "$t"
  CHECK_DIR="$t/check"   # never the real build-check tree: that one must belong to $ROOT
  r="$t/repo"
  if [ ! -e "$r/.git" ]; then git init -q "$r"; fi
  g() { git -C "$r" -c user.name=selftest -c user.email=selftest@localhost "$@"; }
  printf 'a\n' > "$r/a.txt"; printf 'b\n' > "$r/b.txt"
  g add a.txt b.txt && g commit -q --allow-empty -m base
  base=$(g rev-parse HEAD)
  printf 'a2\n' >> "$r/a.txt"; g diff -- a.txt > "$t/a.patch"
  printf 'unfinished\n' >> "$r/b.txt"; g add b.txt          # someone else's staged edit
  msg="self-test commit"
  # The message check: the self-test's own message passes; one naming a machine path, given with
  # -m or -F, is refused (the path is split here so this file names none).
  message_check || fail "the message check refused a clean message"
  if (msg="made in /"'home/selftest/tree'; message_check) 2>/dev/null; then fail "the message check passed a machine path (-m)"; fi
  printf 'Title\n\nmade in /%s\n' 'home/selftest/tree' > "$t/msg.txt"
  if (msgfile="$t/msg.txt"; message_check) 2>/dev/null; then fail "the message check passed a machine path (-F)"; fi
  new=$(GIT_AUTHOR_NAME=selftest GIT_AUTHOR_EMAIL=selftest@localhost GIT_COMMITTER_NAME=selftest GIT_COMMITTER_EMAIL=selftest@localhost commit_patches "$r" "$t/index" "$t/a.patch" | tail -1)
  [ "$(g rev-parse HEAD)" = "$new" ] || fail "HEAD did not move"
  [ "$(g rev-parse HEAD~1)" = "$base" ] || fail "parent is wrong"
  g show HEAD:a.txt | grep -q a2 || fail "patch not in the commit"
  ! g show HEAD:b.txt | grep -q unfinished || fail "staged edit leaked into the commit"
  g diff --cached --name-only | grep -qx b.txt || fail "someone else's staged edit was lost"
  ! g diff --cached --name-only | grep -qx a.txt || fail "index not synced for the patch path"
  grep -q unfinished "$r/b.txt" || fail "working tree was touched"
  # The build check: a commit touching code/ whose cargo check fails must not move HEAD.
  head_before=$(g rev-parse HEAD)
  printf 'diff --git a/code/x.txt b/code/x.txt\nnew file mode 100644\n--- /dev/null\n+++ b/code/x.txt\n@@ -0,0 +1 @@\n+x\n' > "$t/c.patch"
  if (CARGO=false build_check=1 commit_patches "$r" "$t/index" "$t/c.patch") >/dev/null 2>&1; then fail "a failing build check committed"; fi
  [ "$(g rev-parse HEAD)" = "$head_before" ] || fail "HEAD moved although the build check failed"
  new2=$( (CARGO=true build_check=1 GIT_AUTHOR_NAME=selftest GIT_AUTHOR_EMAIL=selftest@localhost GIT_COMMITTER_NAME=selftest GIT_COMMITTER_EMAIL=selftest@localhost commit_patches "$r" "$t/index" "$t/c.patch") 2>/dev/null | tail -1)
  [ "$(g rev-parse HEAD)" = "$new2" ] || fail "a passing build check did not commit"
  g reset -q --hard "$base"   # leave the scratch repository at its base for the next run
  echo "check: OK"
  exit 0
fi

[ ${#patches[@]} -gt 0 ] || fail "give the patch file(s) (see --help)"
[ -n "$msg" ] || [ -n "$msgfile" ] || fail "give a message with -m or -F"
message_check || fail "the commit message fails the trace check (LEAK-01, the lines above); nothing committed"
for p in "${patches[@]}"; do [ -f "$p" ] || fail "no such patch: $p"; done
mkdir -p "$ROOT/code/target-verify"
commit=$(commit_patches "$ROOT" "$ROOT/code/target-verify/commit.index" "${patches[@]}" | tail -1)
git -C "$ROOT" log --oneline -1 "$commit"
