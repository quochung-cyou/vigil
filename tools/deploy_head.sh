#!/usr/bin/env bash
# Deploy the last commit with the last commit's own deploy script.
#
# The shared working tree may hold unfinished edits to tools/deploy_web.sh
# (or anything it calls). This runs HEAD's tools/deploy_web.sh --head from a
# clean detached worktree of HEAD (code/target-deploy/tree), sharing
# web/node_modules and the Vercel project link, then copies the new
# docs/DEPLOYMENTS.md row back into the shared tree.
#
#   tools/deploy_head.sh [args for deploy_web.sh]   default: --head
#   tools/deploy_head.sh --check                    self-test; deploys nothing
#
# The Vercel token stays where deploy_web.sh reads it (~/.config/vercel/vigil-token).

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TREE="${DEPLOY_HEAD_TREE:-$ROOT/code/target-deploy/tree}"
LINK="$ROOT/web/.deploy/site/.vercel/project.json"
fail() { echo "ERROR: $*" >&2; exit 1; }

refresh_tree() {
  local sha; sha=$(git -C "$ROOT" rev-parse HEAD)
  if [ ! -e "$TREE/.git" ]; then
    mkdir -p "$(dirname "$TREE")"
    git -C "$ROOT" worktree add -q --detach "$TREE" "$sha"
  fi
  # The previous deploy appended its row to this tree's DEPLOYMENTS.md: undo
  # that before moving, or checkout refuses. Keep the build/stage caches and
  # the shared node_modules link.
  git -C "$TREE" reset -q --hard
  git -C "$TREE" clean -q -fdx -e /web/node_modules -e /web/.deploy
  git -C "$TREE" checkout -q --detach "$sha"
  git -C "$TREE" reset -q --hard "$sha"
  ln -sfn "$ROOT/web/node_modules" "$TREE/web/node_modules"
  if [ -f "$LINK" ]; then
    mkdir -p "$TREE/web/.deploy/site/.vercel"
    cp "$LINK" "$TREE/web/.deploy/site/.vercel/project.json"
  fi
}

if [ "${1:-}" = "--check" ]; then
  bash -n "$0" || fail "syntax"
  git -C "$ROOT" rev-parse --short HEAD >/dev/null || fail "not a git checkout"
  git -C "$ROOT" cat-file -e HEAD:tools/deploy_web.sh || fail "HEAD has no tools/deploy_web.sh"
  [ -d "$ROOT/web/node_modules" ] || fail "web/node_modules missing"
  [ -f "$LINK" ] || echo "note: no Vercel project link yet; deploy_web.sh will create one"
  refresh_tree
  [ "$(git -C "$TREE" rev-parse HEAD)" = "$(git -C "$ROOT" rev-parse HEAD)" ] || fail "tree is not at HEAD"
  git -C "$TREE" diff --quiet HEAD || fail "tree differs from HEAD"
  [ -x "$TREE/tools/deploy_web.sh" ] || fail "HEAD's deploy_web.sh is not executable"
  "$TREE/tools/deploy_web.sh" --check
  echo "check: OK"
  exit 0
fi

[ $# -gt 0 ] || set -- --head
refresh_tree
before=$(wc -l < "$TREE/docs/DEPLOYMENTS.md")
echo "deploy_head: running HEAD $(git -C "$TREE" rev-parse --short HEAD)'s deploy_web.sh $*"
"$TREE/tools/deploy_web.sh" "$@"
# Carry the new log rows into the shared tree (committed with the next commit).
tail -n "+$((before + 1))" "$TREE/docs/DEPLOYMENTS.md" | while IFS= read -r row; do
  grep -qxF -- "$row" "$ROOT/docs/DEPLOYMENTS.md" || printf '%s\n' "$row" >> "$ROOT/docs/DEPLOYMENTS.md"
done
