#!/usr/bin/env bash
# Verify a set of web/ files on their own, on top of the last commit, before
# committing them while other people's unfinished edits sit in the working
# tree. Exports HEAD's web/ into a scratch directory, overlays the listed
# files from the working tree (and applies listed deletions), shares
# node_modules, then runs typecheck, tests, lint and build there.
#
#   tools/verify_on_head.sh [--delete path]... path...   paths relative to web/
#   tools/verify_on_head.sh --check                      self-test (no web build)
#
# Scratch directory: $VERIFY_DIR, default web/.deploy/verify/<HEAD sha>-<n>
# (web/.deploy is gitignored). Exit status is non-zero if any step fails.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WEB="$ROOT/web"
NODE_BIN="${NODE_BIN:-$HOME/tools/node-v24.22.2-linux-x64/bin}"
export PATH="$NODE_BIN:$PATH"

fail() { echo "ERROR: $*" >&2; exit 1; }

overlay=()
deletions=()
check=0
while [ $# -gt 0 ]; do
  case "$1" in
    --check) check=1 ;;
    --delete) deletions+=("${2:?--delete needs a path}"); shift ;;
    -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
    *) overlay+=("$1") ;;
  esac
  shift
done

# Paths must stay inside web/ (no absolute paths, no ..).
valid_path() { case "$1" in /*|*..*) return 1 ;; *) return 0 ;; esac; }

if [ "$check" = 1 ]; then
  bash -n "$0" || fail "syntax"
  valid_path "src/a.ts" || fail "valid_path rejects a normal path"
  ! valid_path "/etc/passwd" || fail "valid_path accepts an absolute path"
  ! valid_path "src/../../x" || fail "valid_path accepts .."
  git -C "$ROOT" rev-parse --short HEAD >/dev/null || fail "not a git checkout"
  [ -x "$NODE_BIN/node" ] || fail "node not found at $NODE_BIN"
  echo "check: OK"
  exit 0
fi

[ ${#overlay[@]} -gt 0 ] || [ ${#deletions[@]} -gt 0 ] || fail "give the web/ paths to verify (see --help)"
for p in "${overlay[@]}" "${deletions[@]}"; do valid_path "$p" || fail "path must be relative to web/: $p"; done

sha=$(git -C "$ROOT" rev-parse --short HEAD)
base="${VERIFY_DIR:-$WEB/.deploy/verify/$sha}"
n=1
while [ -e "$base-$n" ]; do n=$((n + 1)); done
dir="$base-$n"
mkdir -p "$dir"
git -C "$ROOT" archive HEAD web | tar -x -C "$dir"
for p in "${deletions[@]}"; do
  [ -e "$dir/web/$p" ] || fail "--delete $p: not in HEAD"
  mkdir -p "$dir/deleted/$(dirname "$p")"
  mv "$dir/web/$p" "$dir/deleted/$p"
done
for p in "${overlay[@]}"; do
  [ -e "$WEB/$p" ] || fail "$p: not in the working tree"
  mkdir -p "$dir/web/$(dirname "$p")"
  cp -a "$WEB/$p" "$dir/web/$p"
done
ln -sfn "$WEB/node_modules" "$dir/web/node_modules"
echo "verify: HEAD $sha + ${#overlay[@]} file(s), ${#deletions[@]} deletion(s) in $dir"

cd "$dir/web"
status=0
step() {
  local name="$1"; shift
  if "$@" > "$dir/$name.log" 2>&1; then echo "  ok    $name"; else echo "  FAIL  $name (log: $dir/$name.log)"; tail -15 "$dir/$name.log"; status=1; fi
}
step typecheck npx tsc -b
step test npx vitest run
step lint npx eslint . --max-warnings=0
step build npx vite build
[ "$status" = 0 ] && echo "verify: PASS" || echo "verify: FAIL"
exit "$status"
