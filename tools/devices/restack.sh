#!/usr/bin/env bash
# Rebuild the DEVICES patch stack (devices-2..5) on a new base commit.
#
# Each patch is a diff on top of the previous one. When HEAD moves, the code
# hunks still apply but Cargo.toml (workspace members) and Cargo.lock change
# under them. This tool re-applies every patch without those two files, adds
# the patch's workspace member before the members list closes, regenerates
# Cargo.lock with `cargo metadata`, and writes the new chained patch.
#
#   tools/devices/restack.sh BASE N[:MEMBER]...   e.g. restack.sh "$(git rev-parse --short HEAD)" 6 7:vigil-uplink
#   tools/devices/restack.sh --check              self-test of the member insertion (no git, no cargo)
#
# N is a patch number (code/target-devices/out/devices-N.patch, applied in the order given);
# MEMBER is the workspace member that patch adds, if any.
# Clean tree: code/target-devices/clean (a detached worktree; gitignored).
# Patches are read and rewritten in place; the previous set is kept in
# code/target-devices/out/prev-<n>/.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
CLEAN="$ROOT/code/target-devices/clean"
OUT="$ROOT/code/target-devices/out"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
declare -A MEMBER=()
ORDER=()

# Insert `    "crates/NAME",` as the last entry of `members = [ ... ]` in FILE.
add_member() {
  local file="$1" name="$2"
  grep -q "\"crates/$name\"" "$file" && return 0
  awk -v m="    \"crates/$name\"," '
    /^members = \[/ { inm = 1 }
    inm && /^\]/ { print m; inm = 0 }
    { print }
  ' "$file" > "$file.tmp" && mv "$file.tmp" "$file"
}

if [ "${1:-}" = "--check" ]; then
  t="$(mktemp -d)"
  printf '%s\n' '[workspace]' 'members = [' '    "crates/a",' '    "crates/b",' ']' '' '[patch]' 'x = 1' > "$t/Cargo.toml"
  add_member "$t/Cargo.toml" new
  add_member "$t/Cargo.toml" new
  expected=$(printf '%s\n' '[workspace]' 'members = [' '    "crates/a",' '    "crates/b",' '    "crates/new",' ']' '' '[patch]' 'x = 1')
  [ "$(cat "$t/Cargo.toml")" = "$expected" ] || { echo "check: FAIL"; cat "$t/Cargo.toml"; exit 1; }
  echo "check: OK"
  exit 0
fi

base="${1:?usage: restack.sh BASE N[:MEMBER]... | --check}"
shift
[ $# -gt 0 ] || { echo "ERROR: give the patch numbers (see the header)" >&2; exit 1; }
for spec in "$@"; do
  p="${spec%%:*}"
  m=""
  [ "$spec" != "$p" ] && m="${spec#*:}"
  [ -f "$OUT/devices-$p.patch" ] || { echo "ERROR: no $OUT/devices-$p.patch" >&2; exit 1; }
  ORDER+=("$p")
  MEMBER[$p]="$m"
done
n=1
while [ -e "$OUT/prev-$n" ]; do n=$((n + 1)); done
mkdir -p "$OUT/prev-$n"
for p in "${ORDER[@]}"; do cp "$OUT/devices-$p.patch" "$OUT/prev-$n/"; done
git -C "$CLEAN" reset -q --hard
git -C "$CLEAN" checkout -q --detach "$base"
prev_tree="$(git -C "$CLEAN" rev-parse "$base^{tree}")"
for p in "${ORDER[@]}"; do
  excl=(--exclude=code/Cargo.lock)
  [ -n "${MEMBER[$p]}" ] && excl+=(--exclude=code/Cargo.toml)
  git -C "$CLEAN" apply --index "${excl[@]}" "$OUT/prev-$n/devices-$p.patch"
  [ -n "${MEMBER[$p]}" ] && add_member "$CLEAN/code/Cargo.toml" "${MEMBER[$p]}"
  (cd "$CLEAN/code" && "$CARGO" metadata --format-version 1 > /dev/null 2> "$OUT/restack-$p.err") || { tail -5 "$OUT/restack-$p.err"; exit 1; }
  git -C "$CLEAN" add code/Cargo.toml code/Cargo.lock
  git -C "$CLEAN" diff --cached --binary "$prev_tree" --output="$OUT/devices-$p.patch"
  prev_tree="$(git -C "$CLEAN" write-tree)"
  echo "devices-$p: $(grep -c '^diff --git' "$OUT/devices-$p.patch") files on $base"
done
