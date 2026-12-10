#!/usr/bin/env bash
# Run a vigil_cloud database command against a configured database without
# putting its URL on a command line or in any output.
#
#   tools/cloud/db.sh <env-file> <KEY> <vigil_cloud binary> <command>...
#       e.g. tools/cloud/db.sh ~/.config/vigil/cloud.env DATABASE_URL_UNPOOLED code/target/release/vigil_cloud migrate
#   tools/cloud/db.sh --check    self-test (no database)
#
# The env file holds KEY=value lines (mode 600). KEY's value is exported as
# DATABASE_URL to the command only, inside a subshell.

set -euo pipefail

fail() { echo "ERROR: $*" >&2; exit 1; }

value_of() { # file key: print the value of the first KEY= line (quotes removed)
  sed -n "s/^$2=//p" "$1" | head -1 | sed 's/^"\(.*\)"$/\1/'
}

if [ "${1:-}" = "--check" ]; then
  dir=$(mktemp -d)
  printf 'A=1\nKEY="postgres://u:p@h/db"\n' > "$dir/env"
  [ "$(value_of "$dir/env" KEY)" = "postgres://u:p@h/db" ] || fail "value_of"
  [ -z "$(value_of "$dir/env" MISSING)" ] || fail "value_of on a missing key"
  rm -r "$dir"
  bash -n "$0" || fail "syntax"
  echo "check: OK"
  exit 0
fi

[ $# -ge 4 ] || { sed -n '2,10p' "$0"; exit 2; }
env_file=$1 key=$2 bin=$3
shift 3
[ -r "$env_file" ] || fail "$env_file is not readable"
[ "$(stat -c %a "$env_file")" = "600" ] || fail "$env_file must be mode 600"
[ -x "$bin" ] || fail "$bin is not an executable"
url=$(value_of "$env_file" "$key")
[ -n "$url" ] || fail "$key is not set in $env_file"
DATABASE_URL="$url" "$bin" "$@"
