#!/usr/bin/env bash
# Build and test the /dev/irled resource manager.
#
#   code/drivers/irled/build.sh            policy test on the host, then qcc builds for x86_64 and aarch64le
#   code/drivers/irled/build.sh --check    policy test on the host only (no QNX SDP needed)
#
# Outputs: code/target-devices/irled/{test_policy, x86_64/irled, aarch64le/irled}
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
OUT="${IRLED_OUT:-$HERE/../../target-devices/irled}"
SDP_DIR="${SDP_DIR:-$HOME/qnx800}"
mkdir -p "$OUT"

cc -std=c11 -Wall -Wextra -Werror -O2 -o "$OUT/test_policy" "$HERE/test_policy.c" "$HERE/irled_policy.c"
"$OUT/test_policy"

if [ "${1:-}" = "--check" ]; then
  exit 0
fi

[ -f "$SDP_DIR/qnxsdp-env.sh" ] || { echo "ERROR: QNX SDP not found at $SDP_DIR" >&2; exit 1; }
# shellcheck disable=SC1091
source "$SDP_DIR/qnxsdp-env.sh" >/dev/null
for v in x86_64 aarch64le; do
  mkdir -p "$OUT/$v"
  qcc -Vgcc_nto$v -Wall -Wextra -Werror -O2 -o "$OUT/$v/irled" "$HERE/irled.c" "$HERE/irled_policy.c"
  echo "built $OUT/$v/irled"
done
