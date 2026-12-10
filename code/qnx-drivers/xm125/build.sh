#!/usr/bin/env bash
# Build and test libxm125, xm125-stream and xm125-emu.
#
#   xm125/build.sh            host: unit tests, then the client against the emulator over a
#                             pseudo-terminal; then qcc builds for QNX aarch64le and x86_64
#   xm125/build.sh --check    host only (no QNX SDP needed)
#
# Outputs: $XM125_OUT (default ../build/xm125): host/{test_xm125,xm125-stream,xm125-emu},
#          <arch>/{libxm125.a,xm125-stream,xm125-emu} for aarch64le and x86_64.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${XM125_OUT:-$HERE/../build/xm125}"
SDP_DIR="${SDP_DIR:-$HOME/qnx800}"
CC="${CC:-cc}"
FLAGS=(-std=gnu11 -Wall -Wextra -Werror -O2 -I"$HERE/include")
LIB=("$HERE/src/xm125_proto.c" "$HERE/src/xm125_json.c" "$HERE/src/xm125_client.c" "$HERE/src/xm125_serial.c")
EMU=("$HERE/emu/xm125_emu.c" "$HERE/src/xm125_fixture.c")

fail() { echo "ERROR: $*" >&2; exit 1; }
# A folder as the log names it: from the repository's top folder when it lies in it, else by its
# last component, never by a machine's folders.
TOP="$(cd "$HERE/../../.." && pwd -P)"
shown() { local p; p="$(realpath -m "$1")"; case "$p" in "$TOP"/*) echo "${p#"$TOP"/}" ;; *) basename "$p" ;; esac; }

mkdir -p "$OUT/host"
"$CC" "${FLAGS[@]}" -o "$OUT/host/test_xm125" "$HERE/test/test_xm125.c" "${EMU[@]}" "${LIB[@]}" -lm
"$CC" "${FLAGS[@]}" -o "$OUT/host/xm125-stream" "$HERE/tools/xm125_stream.c" "${LIB[@]}" -lm
"$CC" "${FLAGS[@]}" -o "$OUT/host/xm125-emu" "$HERE/emu/xm125_emu_main.c" "${EMU[@]}" "${LIB[@]}" -lm
"$OUT/host/test_xm125"

# The two programs over a pseudo-terminal: the same path a QNX /dev/serN takes.
run="$(mktemp -d)"
"$OUT/host/xm125-emu" --pty --pty-path-file "$run/pty" --line-baud 115200 > "$run/emu.out" 2> "$run/emu.err" &
emu=$!
for _ in $(seq 50); do [ -s "$run/pty" ] && break; sleep 0.1; done
[ -s "$run/pty" ] || fail "emulator did not create a pty ($run)"
SESSION=(--start-point 120 --num-points 21 --step 24 --profile 3 --hwaas 32 --spf 16 --sweep-rate 1000 --frame-rate 20)
"$OUT/host/xm125-stream" -d "$(cat "$run/pty")" -b 921600 -n 40 "${SESSION[@]}" --raw "$run/frames.bin" > "$run/stream.out" ||
  { cat "$run/stream.out"; fail "xm125-stream"; }
wait "$emu" || { cat "$run/emu.err"; fail "emulator exit"; }
client="$(grep '^XM125-RESULT' "$run/stream.out")"
server="$(grep '^XM125-EMU-SUMMARY' "$run/emu.out")"
echo "$client"
echo "$server"
crc_c="$(sed -n 's/.* crc32=\([0-9a-f]*\).*/\1/p' <<< "$client")"
crc_s="$(sed -n 's/.* crc32=\([0-9a-f]*\).*/\1/p' <<< "$server")"
[ -n "$crc_c" ] && [ "$crc_c" = "$crc_s" ] || fail "payload CRC: client $crc_c, emulator $crc_s"
grep -q 'status=PASS frames=40 ' <<< "$client" || fail "client did not pass"
grep -q 'frames=40 .* errors=0 baud=921600 setup=1 started=1 stopped=1' <<< "$server" || fail "emulator summary"
echo "pty end-to-end: PASS (40 frames, CRC $crc_c on both ends)"
# Frames recorded by the client (--raw) and replayed by the emulator (--iq-file) arrive unchanged.
[ "$(stat -c %s "$run/frames.bin")" -eq $((40 * 16 * 21 * 4)) ] || fail "--raw wrote $(stat -c %s "$run/frames.bin") bytes"
: > "$run/pty"
"$OUT/host/xm125-emu" --pty --pty-path-file "$run/pty" --iq-file "$run/frames.bin" > "$run/emu2.out" 2> "$run/emu2.err" &
emu=$!
for _ in $(seq 50); do [ -s "$run/pty" ] && break; sleep 0.1; done
"$OUT/host/xm125-stream" -d "$(cat "$run/pty")" -b 921600 -n 40 "${SESSION[@]}" > "$run/stream2.out" ||
  { cat "$run/stream2.out"; fail "xm125-stream (replay)"; }
wait "$emu" || { cat "$run/emu2.err"; fail "emulator exit (replay)"; }
crc_r="$(sed -n 's/^XM125-RESULT.* crc32=\([0-9a-f]*\).*/\1/p' "$run/stream2.out")"
[ "$crc_r" = "$crc_c" ] || fail "replayed frames CRC $crc_r, recorded $crc_c"
echo "record and replay: PASS (40 frames through --raw and --iq-file, CRC $crc_r)"
# One emulator, two client sessions (--keep-going): a summary per session, each matching its client.
: > "$run/pty"
"$OUT/host/xm125-emu" --pty --pty-path-file "$run/pty" --keep-going > "$run/emu3.out" 2> "$run/emu3.err" &
emu=$!
for _ in $(seq 50); do [ -s "$run/pty" ] && break; sleep 0.1; done
for n in 10 25; do
  "$OUT/host/xm125-stream" -d "$(cat "$run/pty")" -b 921600 -n "$n" "${SESSION[@]}" > "$run/stream3_$n.out" ||
    { cat "$run/stream3_$n.out"; fail "xm125-stream (session of $n)"; }
done
# The emulator writes a session's summary just after its stop reply; give it that moment.
for _ in $(seq 50); do [ "$(grep -c '^XM125-EMU-SUMMARY' "$run/emu3.out")" -ge 2 ] && break; sleep 0.1; done
kill "$emu"; wait "$emu" 2>/dev/null || true
for n in 10 25; do
  c="$(sed -n 's/^XM125-RESULT.* crc32=\([0-9a-f]*\).*/\1/p' "$run/stream3_$n.out")"
  grep -q "^XM125-EMU-SUMMARY frames=$n .* crc32=$c " "$run/emu3.out" || { cat "$run/emu3.out"; fail "no emulator session of $n frames with CRC $c"; }
done
echo "two sessions on one emulator: PASS (10 and 25 frames, each CRC matched)"

[ "${1:-}" = "--check" ] && exit 0

[ -f "$SDP_DIR/qnxsdp-env.sh" ] || fail "QNX SDP not found at $SDP_DIR"
# shellcheck disable=SC1091
source "$SDP_DIR/qnxsdp-env.sh" >/dev/null
for arch in aarch64le x86_64; do
  d="$OUT/$arch"
  mkdir -p "$d/obj"
  objs=()
  for src in "${LIB[@]}"; do
    o="$d/obj/$(basename "${src%.c}").o"
    qcc -Vgcc_nto$arch "${FLAGS[@]}" -c -o "$o" "$src"
    objs+=("$o")
  done
  "nto${arch%le}-ar" rcs "$d/libxm125.a" "${objs[@]}" # ntoaarch64-ar, ntox86_64-ar
  qcc -Vgcc_nto$arch "${FLAGS[@]}" -o "$d/xm125-stream" "$HERE/tools/xm125_stream.c" "$d/libxm125.a" -lm
  qcc -Vgcc_nto$arch "${FLAGS[@]}" -o "$d/xm125-emu" "$HERE/emu/xm125_emu_main.c" "${EMU[@]}" "$d/libxm125.a" -lm -lsocket
  echo "built $(shown "$d")/{libxm125.a,xm125-stream,xm125-emu}"
done
