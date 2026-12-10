#!/usr/bin/env bash
# Build and test the RP1 UART bring-up tools: rp1-uart.sh, uart-check, uart-echo.
#
#   rp1-uart/build.sh           host checks, then qcc builds for QNX aarch64le and x86_64
#   rp1-uart/build.sh --check   host checks only (no QNX SDP needed)
#
# Host checks: rp1-uart.sh --self-test; uart-check against uart-echo over a pty
#   (1) no line timing: integrity PASS, timing reported "not-physical";
#   (2) echo paced at the configured rate: PASS with ratio ~1;
#   (3) echo paced 5 % slow (a wrong clock): FAIL on the rate;
#   (4) no far end: FAIL, bytes lost.
# Outputs: $RP1_UART_OUT (default ../build/rp1-uart): host/, aarch64le/, x86_64/.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
XM="$HERE/../xm125"
OUT="${RP1_UART_OUT:-$HERE/../build/rp1-uart}"
SDP_DIR="${SDP_DIR:-$HOME/qnx800}"
CC="${CC:-cc}"
FLAGS=(-std=gnu11 -Wall -Wextra -Werror -O2 -I"$XM/include")
SER=("$XM/src/xm125_serial.c")
FIX=("$XM/src/xm125_fixture.c")

fail() { echo "ERROR: $*" >&2; exit 1; }
# A folder as the log names it: from the repository's top folder when it lies in it, else by its
# last component, never by a machine's folders.
TOP="$(cd "$HERE/../../.." && pwd -P)"
shown() { local p; p="$(realpath -m "$1")"; case "$p" in "$TOP"/*) echo "${p#"$TOP"/}" ;; *) basename "$p" ;; esac; }

sh "$HERE/rp1-uart.sh" --self-test
mkdir -p "$OUT/host"
"$CC" "${FLAGS[@]}" -o "$OUT/host/uart-check" "$HERE/uart_check.c" "${SER[@]}" -lpthread
"$CC" "${FLAGS[@]}" -o "$OUT/host/uart-echo" "$HERE/uart_echo.c" "${SER[@]}" "${FIX[@]}"

run="$(mktemp -d)"
echo_case() { # name baud line_baud expect(PASS|FAIL) pattern [uart-echo options]
  local name="$1" baud="$2" lb="$3" expect="$4" pat="$5"
  shift 5
  : > "$run/pty"
  "$OUT/host/uart-echo" --pty --pty-path-file "$run/pty" --line-baud "$lb" --idle-exit 1 "$@" > "$run/echo.out" &
  local e=$!
  for _ in $(seq 50); do [ -s "$run/pty" ] && break; sleep 0.1; done
  local res
  res="$("$OUT/host/uart-check" -d "$(cat "$run/pty")" -b "$baud" --seconds 2 || true)"
  wait "$e" || true
  echo "$name: $res"
  grep -q "status=$expect" <<< "$res" || fail "$name: expected $expect"
  grep -q -- "$pat" <<< "$res" || fail "$name: expected '$pat'"
}
echo_case "no line timing" 115200 0 PASS "timing=not-physical"
echo_case "paced at the baud rate" 115200 115200 PASS "timing=physical"
echo_case "paced 5 % slow" 115200 109440 FAIL "line rate differs"
echo_case "no echo at the far end" 115200 0 FAIL "bytes lost" --silent
echo "rp1-uart host checks: PASS"

[ "${1:-}" = "--check" ] && exit 0

[ -f "$SDP_DIR/qnxsdp-env.sh" ] || fail "QNX SDP not found at $SDP_DIR"
# shellcheck disable=SC1091
source "$SDP_DIR/qnxsdp-env.sh" >/dev/null
for arch in aarch64le x86_64; do
  mkdir -p "$OUT/$arch"
  qcc -Vgcc_nto$arch "${FLAGS[@]}" -o "$OUT/$arch/uart-check" "$HERE/uart_check.c" "${SER[@]}"
  qcc -Vgcc_nto$arch "${FLAGS[@]}" -o "$OUT/$arch/uart-echo" "$HERE/uart_echo.c" "${SER[@]}" "${FIX[@]}" -lsocket
  cp "$HERE/rp1-uart.sh" "$OUT/$arch/rp1-uart.sh"
  echo "built $(shown "$OUT/$arch")/{uart-check,uart-echo,rp1-uart.sh}"
done
