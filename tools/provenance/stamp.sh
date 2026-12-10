#!/usr/bin/env bash
# The commit a run is stamped with (ledger N-29), for shell. One rule set with
# code/crates/vigil-provenance (Rust) and tools/provenance/stamp.py (Python), written once in
# tools/provenance/stamp_vectors.json; tools/provenance/test_stamp.py runs those vectors and a real
# temporary checkout through this file (check.py --check runs it, so the gate does).
#
# Sourced (functions) or run (subcommands):
#
#   vigil_stamp [--commit SHA] [--draft]        stamp.sh stamp [--commit SHA] [--draft]
#       The stamp as a record's JSON fields, {"commit":"<sha>"} or {"draft":true}. The commit comes
#       from --commit or $VIGIL_COMMIT, never from git: a full id, 40 lower-case hex digits;
#       "+wip", "-dirty", short, upper-case, empty and differing values are refused. --draft (a
#       run that publishes nothing) records no commit and does not read $VIGIL_COMMIT; a run with
#       neither is refused, so no run becomes a draft by forgetting.
#
#   vigil_commit                                stamp.sh commit
#       The checked $VIGIL_COMMIT alone, for a text record (docs/DEPLOYMENTS.md).
#
#   vigil_commit_from_checkout TREE             stamp.sh from-checkout TREE
#       For entry points only (deploy_web.sh, gate.sh, hil.sh, a person starting a data run), and
#       the one place a stamp asks git: the HEAD of TREE when TREE is a clean checkout of its own.
#       Refused: TREE with no .git of its own (an archive copy, e.g. under code/target-*/, where git
#       would answer for the enclosing repository: pass VIGIL_COMMIT=<the commit it was archived
#       from> instead), TREE that is not the checkout's top level, and uncommitted or untracked
#       changes (ignored files do not count).
#           export VIGIL_COMMIT=$(tools/provenance/stamp.sh from-checkout "$ROOT")
#
#   vigil_commit_unchanged TREE SHA             stamp.sh unchanged TREE SHA
#       At the end of a publishing run: success only when TREE is still a clean checkout at SHA,
#       so a run whose HEAD moved or whose tree changed under it publishes nothing.
#
#   stamp.sh --check                            the self-test (test_stamp.py)

VIGIL_STAMP_ENV=VIGIL_COMMIT

_vigil_stamp_refuse() {
  printf 'stamp: %s\n' "$*" >&2
  return 1
}

# VALUE SOURCE: print VALUE when it is a full commit id, else refuse naming SOURCE.
_vigil_stamp_checked() {
  local v=$1 src=$2
  if [[ -z $v ]]; then
    _vigil_stamp_refuse "$src is set but empty (a failed \$(...)?)"
    return 1
  fi
  if [[ ! $v =~ ^[0-9a-f]{40}$ ]]; then
    _vigil_stamp_refuse "$src=${v@Q} is not a full commit id (40 lower-case hex digits; \"+wip\", \"-dirty\" and short ids are refused)"
    return 1
  fi
  printf '%s' "$v"
}

_vigil_stamp_no_commit() {
  _vigil_stamp_refuse "no commit: give --commit SHA or set $VIGIL_STAMP_ENV to the full commit id this run's code is at (tools/provenance/stamp.sh from-checkout), or --draft for a run that publishes nothing"
}

vigil_stamp() {
  local commit='' have_commit=0 draft=0 arg='' env=''
  while (($#)); do
    case $1 in
      --commit)
        if (($# < 2)); then
          _vigil_stamp_refuse "--commit needs a value"
          return 1
        fi
        commit=$2 have_commit=1
        shift 2
        ;;
      --commit=*)
        commit=${1#--commit=} have_commit=1
        shift
        ;;
      --draft)
        draft=1
        shift
        ;;
      *)
        _vigil_stamp_refuse "unknown argument ${1@Q} (vigil_stamp [--commit SHA] [--draft])"
        return 1
        ;;
    esac
  done
  if ((draft)); then
    if ((have_commit)); then
      _vigil_stamp_refuse "--draft records no commit: give --commit for a stamped run, or --draft, not both"
      return 1
    fi
    printf '{"draft":true}\n'
    return 0
  fi
  if ((have_commit)); then
    arg=$(_vigil_stamp_checked "$commit" --commit) || return 1
  fi
  if [[ -n ${VIGIL_COMMIT+set} ]]; then
    env=$(_vigil_stamp_checked "$VIGIL_COMMIT" "$VIGIL_STAMP_ENV") || return 1
  fi
  if [[ -n $arg && -n $env && $arg != "$env" ]]; then
    _vigil_stamp_refuse "--commit $arg and $VIGIL_STAMP_ENV=$env differ: one run, one commit"
    return 1
  fi
  if [[ -z $arg && -z $env ]]; then
    _vigil_stamp_no_commit
    return 1
  fi
  printf '{"commit":"%s"}\n' "${arg:-$env}"
}

vigil_commit() {
  local c
  if [[ -z ${VIGIL_COMMIT+set} ]]; then
    _vigil_stamp_no_commit
    return 1
  fi
  c=$(_vigil_stamp_checked "$VIGIL_COMMIT" "$VIGIL_STAMP_ENV") || return 1
  printf '%s\n' "$c"
}

# git, answering for TREE only: no inherited GIT_DIR or work tree can redirect it.
_vigil_stamp_git() {
  env -u GIT_DIR -u GIT_WORK_TREE -u GIT_INDEX_FILE -u GIT_COMMON_DIR -u GIT_OBJECT_DIRECTORY git -C "$@"
}

vigil_commit_from_checkout() {
  local tree top status head
  if (($# != 1)); then
    _vigil_stamp_refuse "vigil_commit_from_checkout TREE"
    return 1
  fi
  if ! tree=$(cd "$1" 2>/dev/null && pwd -P); then
    _vigil_stamp_refuse "$1: no such directory"
    return 1
  fi
  if [[ ! -e $tree/.git ]]; then
    _vigil_stamp_refuse "$tree is not a checkout (no .git of its own: an archive copy, where git would answer for the enclosing repository; pass $VIGIL_STAMP_ENV=<the commit it was archived from> instead)"
    return 1
  fi
  if ! top=$(_vigil_stamp_git "$tree" rev-parse --show-toplevel 2>/dev/null) || ! top=$(cd "$top" && pwd -P); then
    _vigil_stamp_refuse "$tree: git cannot read it as a checkout"
    return 1
  fi
  if [[ $top != "$tree" ]]; then
    _vigil_stamp_refuse "$tree is not the checkout's top level ($top)"
    return 1
  fi
  if ! status=$(_vigil_stamp_git "$tree" status --porcelain --untracked-files=normal); then
    _vigil_stamp_refuse "$tree: git status failed"
    return 1
  fi
  if [[ -n $status ]]; then
    _vigil_stamp_refuse "$tree has uncommitted or untracked changes ($(wc -l <<<"$status") paths): commit them, or run from a clean checkout"
    return 1
  fi
  if ! head=$(_vigil_stamp_git "$tree" rev-parse --verify --quiet 'HEAD^{commit}'); then
    _vigil_stamp_refuse "$tree has no commit at HEAD"
    return 1
  fi
  head=$(_vigil_stamp_checked "$head" "HEAD of $tree") || return 1
  printf '%s\n' "$head"
}

vigil_commit_unchanged() {
  local want now
  if (($# != 2)); then
    _vigil_stamp_refuse "vigil_commit_unchanged TREE SHA"
    return 1
  fi
  want=$(_vigil_stamp_checked "$2" SHA) || return 1
  if ! now=$(vigil_commit_from_checkout "$1"); then
    _vigil_stamp_refuse "$1 is no longer a clean checkout at $want: the tree changed during the run"
    return 1
  fi
  if [[ $now != "$want" ]]; then
    _vigil_stamp_refuse "HEAD moved during the run: it started at $want and is now $now"
    return 1
  fi
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  set -euo pipefail
  case ${1:-} in
    stamp)
      shift
      vigil_stamp "$@"
      ;;
    commit)
      shift
      (($# == 0)) || { _vigil_stamp_refuse "stamp.sh commit takes no arguments"; exit 2; }
      vigil_commit
      ;;
    from-checkout)
      shift
      vigil_commit_from_checkout "$@"
      ;;
    unchanged)
      shift
      vigil_commit_unchanged "$@"
      ;;
    --check)
      exec python3 -I "$(dirname -- "${BASH_SOURCE[0]}")/test_stamp.py"
      ;;
    *)
      sed -n '2,33p' "${BASH_SOURCE[0]}" >&2
      exit 2
      ;;
  esac
fi
