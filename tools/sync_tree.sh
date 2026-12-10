#!/usr/bin/env bash
# Bring the shared working tree up to HEAD for files that commits changed but
# nobody is editing here.
#
# Patches are committed through a private index (tools/commit_patch.sh), so a
# patch built in a clean tree of its own never reaches the shared working
# tree. Its files show as deleted or reverted there, and builds in
# the shared tree miss the new code. For every path changed between SINCE and
# HEAD, this does a three-way check:
#   working file == HEAD's          -> already current
#   working file == SINCE's version -> stale, nobody edited it: take HEAD's
#   anything else                   -> someone's local edits: report, never touch
# Dry run by default; --apply writes.
#
#   tools/sync_tree.sh --since <commit> [--exclude path]... [--merge] [--apply]
#   (--merge: three-way merge local edits with the committed change; written only
#    when git merge-file merges cleanly, otherwise reported)
#   tools/sync_tree.sh --check          self-test in a scratch repository

set -euo pipefail

ROOT="${SYNC_TREE_REPO:-$(cd "$(dirname "$0")/.." && pwd)}"
fail() { echo "ERROR: $*" >&2; exit 1; }

since=""
apply=0
merge=0
check=0
excludes=()
while [ $# -gt 0 ]; do
  case "$1" in
    --since) since="${2:?--since needs a commit}"; shift ;;
    --exclude) excludes+=("${2:?--exclude needs a path}"); shift ;;
    --apply) apply=1 ;;
    --merge) merge=1 ;;
    --check) check=1 ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) fail "unknown argument: $1" ;;
  esac
  shift
done

# blob id of PATH at REV, or "-" when absent there
blob_at() { git -C "$1" rev-parse -q --verify "$2:$3" 2>/dev/null || echo "-"; }
# blob id of the working file, or "-" when missing
blob_work() { if [ -e "$1/$2" ]; then git -C "$1" hash-object -- "$2"; else echo "-"; fi; }

sync_paths() {
  local repo="$1" from="$2" do_apply="$3"; shift 3
  local excl=("$@") n_cur=0 n_stale=0 n_conf=0 n_merged=0
  while IFS= read -r p; do
    [ -n "$p" ] || continue
    local skip=0
    for e in "${excl[@]}"; do [ "$p" = "$e" ] && skip=1; done
    if [ "$skip" = 1 ]; then echo "  excluded  $p"; continue; fi
    local head old work
    head=$(blob_at "$repo" HEAD "$p"); old=$(blob_at "$repo" "$from" "$p"); work=$(blob_work "$repo" "$p")
    if [ "$work" = "$head" ]; then
      n_cur=$((n_cur + 1))
    elif [ "$work" = "$old" ]; then
      n_stale=$((n_stale + 1))
      echo "  stale     $p"
      if [ "$do_apply" = 1 ]; then
        if [ "$head" = "-" ]; then
          git -C "$repo" rm -q --cached --ignore-unmatch -- "$p" >/dev/null
          mkdir -p "$repo/code/target-verify/sync-removed/$(dirname "$p")"
          mv "$repo/$p" "$repo/code/target-verify/sync-removed/$p"
        else
          git -C "$repo" checkout -q HEAD -- "$p"
        fi
      fi
    elif [ "$merge" = 1 ] && [ "$old" != "-" ] && [ "$head" != "-" ] && [ "$work" != "-" ]; then
      # Three-way merge: the committed change (old -> HEAD) onto the local edits (old -> work).
      local tmp="$repo/code/target-verify/sync-merge"; mkdir -p "$tmp"
      git -C "$repo" cat-file blob "$old" > "$tmp/base"; git -C "$repo" cat-file blob "$head" > "$tmp/head"
      cp "$repo/$p" "$tmp/work"
      if git merge-file -q -p "$tmp/work" "$tmp/base" "$tmp/head" > "$tmp/merged" 2>/dev/null; then
        n_merged=$((n_merged + 1)); echo "  merged    $p"
        if [ "$do_apply" = 1 ]; then cat "$tmp/merged" > "$repo/$p"; fi
      else
        n_conf=$((n_conf + 1)); echo "  CONFLICT  $p (overlapping edits; left as is)"
      fi
    else
      n_conf=$((n_conf + 1))
      echo "  CONFLICT  $p (local edits on top of an older version; left as is)"
    fi
  done < <(git -C "$repo" diff --name-only --no-renames "$from" HEAD)
  echo "sync_tree: $n_cur current, $n_stale stale, $n_merged merged$([ "$do_apply" = 1 ] && echo " (written)"), $n_conf conflicts"
}

if [ "$check" = 1 ]; then
  bash -n "$0" || fail "syntax"
  # #205: no git the self-test runs (its own, or sync_paths' on its scratch repository) inherits
  # a variable that sends git to another repository, work tree or index.
  . "$(dirname "$0")/provenance/git_env.sh" && vigil_git_own_repo || fail "tools/provenance/git_env.sh"
  t="$ROOT/code/target-verify/sync-selftest"
  mkdir -p "$t"
  r="$t/repo"
  [ -e "$r/.git" ] || git init -q "$r"
  g() { git -C "$r" -c user.name=selftest -c user.email=selftest@localhost "$@"; }
  printf 'a1\n' > "$r/a.txt"; printf 'b1\n' > "$r/b.txt"; printf 'c1\n' > "$r/c.txt"
  printf 'd1\nd2\nd3\nd4\nd5\n' > "$r/d.txt"
  g add a.txt b.txt c.txt d.txt && g commit -q --allow-empty -m base
  base=$(g rev-parse HEAD)
  printf 'a2\n' > "$r/a.txt"; printf 'b2\n' > "$r/b.txt"; printf 'c2\n' > "$r/c.txt"
  printf 'D1\nd2\nd3\nd4\nd5\n' > "$r/d.txt"       # the commit changes d's first line
  g commit -q -am next
  g checkout -q "$base" -- a.txt b.txt c.txt d.txt  # the working tree is back at base (stale)
  printf 'b-local\n' > "$r/b.txt"                   # someone edits b on top of the old version
  printf 'd1\nd2\nd3\nd4\nd5-local\n' > "$r/d.txt"  # ... and d's last line (no overlap)
  g reset -q                                        # unstage
  merge=1
  out=$(sync_paths "$r" "$base" 1 c.txt)
  grep -q "^  stale     a.txt" <<<"$out" || fail "a.txt not detected stale"
  grep -q "^  CONFLICT  b.txt" <<<"$out" || fail "b.txt (overlapping) not reported as conflict"
  grep -q "^  merged    d.txt" <<<"$out" || fail "d.txt (non-overlapping) not merged"
  grep -q "^  excluded  c.txt" <<<"$out" || fail "c.txt not excluded"
  [ "$(cat "$r/a.txt")" = "a2" ] || fail "a.txt not updated"
  [ "$(cat "$r/b.txt")" = "b-local" ] || fail "local edit was touched"
  [ "$(cat "$r/c.txt")" = "c1" ] || fail "excluded file was touched"
  [ "$(head -1 "$r/d.txt")" = "D1" ] && [ "$(tail -1 "$r/d.txt")" = "d5-local" ] || fail "d.txt merge lost a side"
  g reset -q --hard "$base"; g update-ref refs/heads/selftest-tmp HEAD
  echo "check: OK"
  exit 0
fi

[ -n "$since" ] || fail "give --since <commit> (see --help)"
git -C "$ROOT" rev-parse -q --verify "$since^{commit}" >/dev/null || fail "not a commit: $since"
sync_paths "$ROOT" "$since" "$apply" "${excludes[@]}"
