#!/usr/bin/env bash
# Build and test the E-Call firmware (pendant and receiver modem, TI CC1312R).
#
#   code/firmware/ecall/build.sh --check   host tests of the portable code against the shared vectors
#   code/firmware/ecall/build.sh --qemu    the same, then the same tests cross-built for a Cortex-M4
#                                          (arm-none-eabi-gcc) and run on QEMU's mps2-an386 board
#   code/firmware/ecall/build.sh           all of that, then the two CC1312R images (target/), which
#                                          need the TI SimpleLink CC13xx/CC26xx SDK and SysConfig
#                                          (tools/devices/fetch_ti.sh); an error if they are missing
#
# Outputs: code/target-devices/ecall-fw/{host,m4,cc1312r}/
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
OUT="${ECALL_FW_OUT:-$ROOT/code/target-devices/ecall-fw}"
VEC="$HERE/vectors"
SRC=(ecall_aes.c ecall_ccm.c ecall_counter.c ecall_carrier.c ecall_frame.c ecall_pendant.c ecall_link.c ecall_guard.c)
mode="${1:-all}"
case "$mode" in --check | --qemu | all) ;; *) echo "usage: $0 [--check | --qemu]" >&2; exit 2 ;; esac

# 1. Host: strict warnings, sanitizers, every vector.
mkdir -p "$OUT/host"
cc -std=c11 -Wall -Wextra -Werror -Wconversion -Wshadow -O1 -g -fsanitize=address,undefined -fno-sanitize-recover=all \
  -o "$OUT/host/test_ecall" "$HERE/tests/test_ecall.c" "${SRC[@]/#/$HERE/}"
"$OUT/host/test_ecall" "$VEC"
[ "$mode" = "--check" ] && exit 0

# 2. Cortex-M4 (the CC1312R's core) on QEMU, the vectors read over semihosting.
command -v arm-none-eabi-gcc >/dev/null || { echo "ERROR: arm-none-eabi-gcc not found (Ubuntu: gcc-arm-none-eabi)" >&2; exit 1; }
command -v qemu-system-arm >/dev/null || { echo "ERROR: qemu-system-arm not found" >&2; exit 1; }
mkdir -p "$OUT/m4"
arm-none-eabi-gcc -std=c11 -Wall -Wextra -Werror -O2 -mcpu=cortex-m4 -mthumb -mfloat-abi=soft \
  --specs=rdimon.specs -T "$HERE/tests/mps2_an386.ld" \
  -o "$OUT/m4/test_ecall.elf" "$HERE/tests/m4_start.c" "$HERE/tests/test_ecall.c" "${SRC[@]/#/$HERE/}"
arm-none-eabi-size "$OUT/m4/test_ecall.elf"
# semihosting exit codes are not passed through on ARMv7-M: the verdict is the test's last line.
log="$OUT/m4/test_ecall.log"
timeout 120 qemu-system-arm -M mps2-an386 -cpu cortex-m4 -nographic -monitor none -serial none \
  -semihosting-config enable=on,target=native,arg=test_ecall,arg="$VEC" \
  -kernel "$OUT/m4/test_ecall.elf" | tee "$log"
tail -n 1 "$log" | grep -q '^ok: [0-9]* checks, 0 failed$' || { echo "ERROR: the Cortex-M4 run did not pass" >&2; exit 1; }
[ "$mode" = "--qemu" ] && exit 0

# 3. The CC1312R images.
"$HERE/target/build_cc1312r.sh" "$OUT/cc1312r"
