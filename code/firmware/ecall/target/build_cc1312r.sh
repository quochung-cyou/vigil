#!/usr/bin/env bash
# Build the two CC1312R images (LAUNCHXL-CC1312R1, FreeRTOS) with TI's SDK and SysConfig.
#
#   code/firmware/ecall/target/build_cc1312r.sh OUT_DIR
#
# Needs tools/devices/fetch_ti.sh's install (TI_TOOLS, default ~/tools/ti) and
# arm-none-eabi-gcc. The compile and link flags are those of the SDK's own GCC
# makefiles for this board (examples/rtos/CC1312R1_LAUNCHXL/prop_rf/*/freertos/gcc).
# From the SDK, unmodified: main_freertos.c (FreeRTOS start-up) and RFQueue.c (the
# radio's data queue), both from examples/.../prop_rf/rfEchoTx. The C library is the Ubuntu
# package's full newlib (its headers match it; the package has no newlib-nano headers).
#
# Outputs: OUT_DIR/{pendant,modem}/{*.elf,*.hex,*.map}, and the sizes.
set -euo pipefail

OUT="${1:?usage: $0 OUT_DIR}"
HERE="$(cd "$(dirname "$0")" && pwd)"
FW="$(cd "$HERE/.." && pwd)"
TI_TOOLS="${TI_TOOLS:-$HOME/tools/ti}"
SDK="$TI_TOOLS/simplelink_cc13xx_cc26xx_sdk_8_33_00_16"
SYSCONFIG="$TI_TOOLS/sysconfig_1.28.2_4845/sysconfig_cli.sh"
EX="$SDK/examples/rtos/CC1312R1_LAUNCHXL/prop_rf/rfEchoTx"
[ -d "$SDK/source" ] && [ -x "$SYSCONFIG" ] || { echo "ERROR: TI SDK or SysConfig missing under $TI_TOOLS (tools/devices/fetch_ti.sh)" >&2; exit 1; }
command -v arm-none-eabi-gcc >/dev/null || { echo "ERROR: arm-none-eabi-gcc not found" >&2; exit 1; }
GCC_LIB="$(dirname "$(arm-none-eabi-gcc -mcpu=cortex-m4 -mthumb -mfloat-abi=hard -mfpu=fpv4-sp-d16 -print-libgcc-file-name)")"

CFLAGS=(-mcpu=cortex-m4 -march=armv7e-m -mthumb -std=c99 -mfloat-abi=hard -mfpu=fpv4-sp-d16
  -ffunction-sections -fdata-sections -g -gstrict-dwarf -Wall -Werror -Os
  "-I$SDK/source" "-I$SDK/kernel/freertos" "-I$SDK/source/ti/posix/gcc"
  "-I$SDK/source/third_party/freertos/include" "-I$SDK/source/third_party/freertos/portable/GCC/ARM_CM4F"
  "-I$EX")
# TI's POSIX headers reach the C library's as <../include/sys/types.h>, from an include directory
# beside it (the Arm toolchain's layout). The Ubuntu package's headers sit behind a symlink, where
# ".." does not lead back, so the build makes that layout: OUT/libc/include -> the headers.
LIBC_INC="$(readlink -f "$(dirname "$(arm-none-eabi-gcc -print-file-name=libc.a)")/../include")"
mkdir -p "$OUT/libc/dir"
ln -sfn "$LIBC_INC" "$OUT/libc/include"
CFLAGS+=("-I$OUT/libc/dir")

build() {
  local name="$1" main="$2"; shift 2
  local portable=("$@")
  local dir="$OUT/$name" gen="$OUT/$name/gen"
  mkdir -p "$gen"
  "$SYSCONFIG" --compiler gcc --product "$SDK/.metadata/product.json" --output "$gen" "$HERE/$name.syscfg" > "$dir/sysconfig.log"
  local objs=()
  for src in "$HERE/$main" "$EX/freertos/main_freertos.c" "$EX/RFQueue.c" "${portable[@]/#/$FW/}" "$gen"/*.c; do
    local obj="$dir/$(basename "${src%.c}").o"
    arm-none-eabi-gcc "${CFLAGS[@]}" "-I$gen" "@$gen/ti_utils_build_compiler.opt" -c "$src" -o "$obj"
    objs+=("$obj")
  done
  # The NVS region (the pendant's carrier and counter journals and pairing) at a fixed address,
  # so a firmware of another size finds it where the last one left it; the counter journal is at
  # 0x50000 as before, the carrier journal in the two sectors below it.
  local nvs=()
  if [ "$name" = pendant ]; then nvs=(-Wl,--section-start=.nvs=0x4C000); fi
  arm-none-eabi-gcc -mcpu=cortex-m4 -march=armv7e-m -mthumb -mfloat-abi=hard -mfpu=fpv4-sp-d16 \
    -nostartfiles -static -Wl,--gc-sections "-Wl,-Map,$dir/$name.map" \
    "-Wl,-T,$EX/freertos/gcc/cc13x2_cc26x2_freertos.lds" "${nvs[@]}" \
    "-L$SDK/source" "-L$SDK/kernel/freertos" "-L$GCC_LIB" \
    "${objs[@]}" "$gen/ti_utils_build_linker.cmd.genlibs" \
    -lgcc -lc -lm -lnosys -o "$dir/$name.elf"
  arm-none-eabi-objcopy -O ihex "$dir/$name.elf" "$dir/$name.hex"
  arm-none-eabi-size "$dir/$name.elf"
}

build pendant pendant_main.c ecall_aes.c ecall_ccm.c ecall_counter.c ecall_carrier.c ecall_frame.c ecall_pendant.c
build modem modem_main.c ecall_carrier.c ecall_counter.c ecall_frame.c ecall_link.c ecall_guard.c
sha256sum "$OUT"/pendant/pendant.hex "$OUT"/modem/modem.hex
