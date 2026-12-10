#!/usr/bin/env bash
# Fetch the public source documents these drivers were written from, and check
# every file against the sha256 recorded in SOURCES.tsv.
#
#   tools/fetch_sources.sh DEST            download every entry into DEST (a new or
#                                          empty directory) and verify it
#   tools/fetch_sources.sh --verify DEST   verify files already in DEST (no network)
#   tools/fetch_sources.sh --add DEST URL REL
#                                          download URL to DEST/REL and print the
#                                          SOURCES.tsv line for it (sha256 measured)
#   tools/fetch_sources.sh --add-list DEST LIST
#                                          --add for every "URL REL" line of LIST
#   tools/fetch_sources.sh --self-test     exercise download, verify and mismatch
#                                          detection with file:// URLs (no network)
#
# SOURCES.tsv: one entry per line, tab-separated: REL  URL  SHA256  NOTE
# ('#' starts a comment line). REL is the path under DEST.
# Downloads are data: nothing fetched is executed.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MANIFEST="${SOURCES_TSV:-$HERE/../SOURCES.tsv}"

fail() { echo "ERROR: $*" >&2; exit 1; }

fetch_one() { # dest rel url
  local dest="$1" rel="$2" url="$3"
  mkdir -p "$(dirname "$dest/$rel")"
  curl -fsSL --max-time 120 -o "$dest/$rel" "$url" || fail "download failed: $url"
}

check_one() { # dest rel sha
  local got
  got="$(sha256sum "$1/$2" | cut -d' ' -f1)"
  if [ "$got" = "$3" ]; then echo "OK   $2"; return 0; fi
  echo "BAD  $2 (sha256 $got, expected $3)"; return 1
}

entries() { grep -v -e '^#' -e '^[[:space:]]*$' "$MANIFEST"; }

run() { # mode dest
  local mode="$1" dest="$2" bad=0 n=0 rel url sha _note
  [ -f "$MANIFEST" ] || fail "no manifest at $MANIFEST"
  mkdir -p "$dest"
  while IFS=$'\t' read -r rel url sha _note; do
    n=$((n + 1))
    [ "$mode" = verify ] || fetch_one "$dest" "$rel" "$url"
    if [ -f "$dest/$rel" ]; then check_one "$dest" "$rel" "$sha" || bad=$((bad + 1))
    else echo "MISS $rel"; bad=$((bad + 1)); fi
  done < <(entries)
  echo "$n entries, $bad failed"
  [ $bad -eq 0 ]
}

self_test() {
  local t; t="$(mktemp -d)"
  mkdir -p "$t/srv" "$t/dest"
  printf 'alpha\n' > "$t/srv/a.txt"
  printf 'beta\n' > "$t/srv/b.txt"
  local sa sb
  sa="$(sha256sum "$t/srv/a.txt" | cut -d' ' -f1)"
  sb="$(sha256sum "$t/srv/b.txt" | cut -d' ' -f1)"
  printf '# test\nx/a.txt\tfile://%s/srv/a.txt\t%s\tfirst\nb.txt\tfile://%s/srv/b.txt\t%s\tsecond\n' \
    "$t" "$sa" "$t" "$sb" > "$t/SOURCES.tsv"
  SOURCES_TSV="$t/SOURCES.tsv" "$0" "$t/dest" > "$t/out1" || { cat "$t/out1"; fail "self-test: fetch"; }
  grep -q '^2 entries, 0 failed' "$t/out1" || fail "self-test: fetch count"
  SOURCES_TSV="$t/SOURCES.tsv" "$0" --verify "$t/dest" > "$t/out2" || fail "self-test: verify"
  printf 'tampered\n' > "$t/dest/b.txt"
  if SOURCES_TSV="$t/SOURCES.tsv" "$0" --verify "$t/dest" > "$t/out3"; then fail "self-test: tamper not detected"; fi
  grep -q '^BAD  b.txt' "$t/out3" || fail "self-test: tamper line"
  local line
  line="$("$0" --add "$t/dest" "file://$t/srv/a.txt" y/a.txt)"
  [ "$line" = "$(printf 'y/a.txt\tfile://%s/srv/a.txt\t%s\t' "$t" "$sa")" ] || fail "self-test: --add line '$line'"
  printf 'file://%s/srv/a.txt l/a.txt\n# comment\nfile://%s/srv/b.txt l/b.txt\n' "$t" "$t" > "$t/list"
  "$0" --add-list "$t/dest" "$t/list" > "$t/out4" || fail "self-test: --add-list"
  [ "$(wc -l < "$t/out4")" -eq 2 ] && grep -q "$sb" "$t/out4" || fail "self-test: --add-list output"
  echo "self-test: OK ($t)"
}

case "${1:-}" in
  --self-test) self_test ;;
  --verify) [ $# -eq 2 ] || fail "--verify DEST"; run verify "$2" ;;
  --add)
    [ $# -eq 4 ] || fail "--add DEST URL REL"
    fetch_one "$2" "$4" "$3"
    printf '%s\t%s\t%s\t\n' "$4" "$3" "$(sha256sum "$2/$4" | cut -d' ' -f1)" ;;
  --add-list)
    [ $# -eq 3 ] || fail "--add-list DEST LIST"
    while read -r url rel; do
      case "$url" in ''|'#'*) continue ;; esac
      "$0" --add "$2" "$url" "$rel"
    done < "$3" ;;
  ""|-h|--help) sed -n '2,17p' "$0"; exit 2 ;;
  *) [ $# -eq 1 ] || fail "usage: DEST"; run fetch "$1" ;;
esac
