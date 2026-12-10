#!/usr/bin/env bash
# The serial tests on QNX SDP 8.0 in QEMU: uart-check against uart-echo, and
# xm125-stream against xm125-emu, through QNX's own devc-ser8250 driving QEMU's
# 16550 UART model, whose far ends are Unix sockets on the host.
#
#   qemu/run-x86-serial.sh            build, bake into a QNX image, boot, run, collect
#   qemu/run-x86-serial.sh --check    prerequisites only
#   qemu/run-x86-serial.sh --collect  stop the VM and write the results of a run that was
#                                     interrupted (console, emulator and echo logs, summary)
#
# The image is the Vigil QNX VM (code/tools/qnx/vm.sh: mkqnximage --type=qemu, x86_64)
# on its own state directory and ports, with two more UARTs, each backed by a host socket:
#   COM2 (0x2f8, IRQ 3) <-> <state>/dut.sock   xm125-emu (the XM125's far end)
#   COM3 (0x3e8, IRQ 5) <-> <state>/loop.sock  uart-echo (a loopback at the far end)
# Both far ends attach before the guest boots, so the guest never waits on the host.
# The image starts one devc-ser8250 for the COM ports with the 1.8432 MHz clock (115200
# baud at most). In its own session the test replaces it with one devc-ser8250 that keeps
# COM1 (the console) as it was and runs COM2 and COM3 on a 14.7456 MHz / 16 clock, so
# 921600 baud is divisor 1, and starts a console shell again.
#
# Seen on 2026-11-12 (runs 3 and 4): after the restart, this devc-ser8250 instance's output
# stalled for tens of minutes and went on as soon as a key was typed on the console, that
# is, when any of its interrupts ran. QEMU's edge-triggered ISA interrupts, with this driver
# configuration, appear to lose transmit-empty events. Run 4's XM125 sessions and its last
# lines depended on such keystrokes. This is an artefact of the emulated 16550s, not of the
# code under test. The RP1 UARTs are PL011s whose interrupts reach the host as MSI-X with an
# acknowledge (RP1 datasheet section 6.2), a different path.
#
# Why x86_64 and not QEMU's PL011: the installed SDP has no aarch64 startup for
# QEMU's virt machine (mkqnximage --arch=aarch64le needs startup-qemu-virt) and no
# x86_64 build of devc-serpl011. See ../README.md.
#
# Environment: QNXDRV_VM_STATE (default ../build/qemu-vm), QNXDRV_RESULTS (default
# ../results/qemu-x86_64), QNXDRV_BUILD (default ../build), QNX_VM_SSH_PORT (2239),
# QNX_VM_GATEWAY_PORT (7711), QNXDRV_FRAMES (10), QNXDRV_TIMEOUT_S (5400),
# QNXDRV_SESSION (the radar session), QNXDRV_LOOP_BYTES (512).
#
# The amounts are small on purpose. Under TCG on a shared host (load average 150-190 on
# 16 cores, 2026-11-12) the guest got about 8 % of a CPU per vCPU, and its serial path
# moved tens of bytes per second; QEMU's UARTs have no line timing either. So the runs
# check the protocol, the driver path and every byte, not rates: the ceiling session's
# 39 points with 2 sweeps per frame at 0.5 Hz, 10 frames, and 512-byte loopbacks, with
# timeouts in minutes.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PKG="$(cd "$HERE/.." && pwd)"
VM="$PKG/../tools/qnx/vm.sh"
STATE="$(realpath -m "${QNXDRV_VM_STATE:-$PKG/build/qemu-vm}")"
OUT="$(realpath -m "${QNXDRV_RESULTS:-$PKG/results/qemu-x86_64}")"
BUILD="$(realpath -m "${QNXDRV_BUILD:-$PKG/build}")"
FRAMES="${QNXDRV_FRAMES:-10}"
LOOP_BYTES="${QNXDRV_LOOP_BYTES:-512}"
TIMEOUT_S="${QNXDRV_TIMEOUT_S:-5400}"
DUT="$STATE/dut.sock" LOOP="$STATE/loop.sock"
export QNX_VM_STATE="$STATE"
export QNX_VM_SSH_PORT="${QNX_VM_SSH_PORT:-2239}"
export QNX_VM_GATEWAY_PORT="${QNX_VM_GATEWAY_PORT:-7711}"
export QNX_VM_READY_MARKER="QNXDRV-READY"
export QNX_VM_BOOT_TIMEOUT_S="${QNX_VM_BOOT_TIMEOUT_S:-$TIMEOUT_S}"
export QNX_VM_QEMU_EXTRA="-chardev socket,id=dut,path=$DUT,server=on,wait=off -device isa-serial,chardev=dut,iobase=0x2f8,irq=3 -chardev socket,id=loop,path=$LOOP,server=on,wait=off -device isa-serial,chardev=loop,iobase=0x3e8,irq=5"
# The ceiling radar's range and points (RadarConfig::breathing_default(0.3, 2.6): 39 points), with
# 2 sweeps per frame at 0.5 Hz instead of 16 at 20 Hz (see above).
SESSION="${QNXDRV_SESSION:---start-point 120 --num-points 39 --step 24 --profile 3 --hwaas 32 --spf 2 --sweep-rate 1000 --frame-rate 0.5 --timeout-ms 600000}"

fail() { echo "ERROR: $*" >&2; exit 1; }
[ -x "$VM" ] || fail "no $VM"
# Never touch another VM: refuse the default Vigil state directory.
case "$STATE" in */code/target/qnx-vm|*/code/target/qnx-vm/) fail "QNXDRV_VM_STATE must not be the shared Vigil VM ($STATE)" ;; esac

summarize() { # t0 t1 (seconds, or empty)
  local clients checks verdict=PASS first crc_c server
  clients="$(grep -ao 'XM125-RESULT.*' "$OUT/console.txt" || true)"
  checks="$(grep -ao 'UART-CHECK.*' "$OUT/console.txt" || true)"
  # The run passes when the first XM125 session (product settings: break, RTS/CTS, every
  # frame) passed with the emulator's CRC, and both loopback checks passed.
  first="$(head -1 <<< "$clients")"
  crc_c="$(sed -n 's/.* crc32=\([0-9a-f]*\).*/\1/p' <<< "$first")"
  server="$(grep -a "^XM125-EMU-SUMMARY frames=$FRAMES .* crc32=$crc_c " "$OUT/emu.out" | tail -1 || true)"
  grep -q "status=PASS frames=$FRAMES " <<< "$first" || verdict=FAIL
  [ -n "$crc_c" ] && [ -n "$server" ] || verdict=FAIL
  grep -q "errors=0 baud=921600 setup=1 started=1 stopped=1" <<< "$server" || verdict=FAIL
  [ "$(grep -c 'status=PASS' <<< "$checks")" -eq 2 ] || verdict=FAIL
  {
    if [ -n "$2" ]; then echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ); wall time $(($2 - $1)) s from boot to the end"
    else echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ); collected after an interrupted run (--collect)"; fi
    echo "qemu: $(qemu-system-x86_64 --version | head -1); accel: $([ -w /dev/kvm ] && echo kvm || echo tcg); host load: $(cut -d' ' -f1-3 /proc/loadavg)"
    echo "guest: $(grep -ao 'QNXDRV-READY.*' "$OUT/console.txt" | tail -1 | cut -d' ' -f2-)"
    grep -aoE 'QNXDRV-(SER-AFTER|DRIVER|STTY|TIME|STEP|DONE).*' "$OUT/console.txt" || true
    echo "uart-check (QNX, ser3 to uart-echo):"
    echo "$checks"
    echo "xm125-stream (QNX, ser2 to xm125-emu), every session in order:"
    echo "$clients"
    echo "xm125-emu (host), every session it completed:"
    grep -a '^XM125-EMU-SUMMARY' "$OUT/emu.out" || true
    echo "echo (host): $(tail -1 "$OUT/echo.out")"
    echo "verdict: $verdict"
  } | tee "$OUT/summary.txt"
  [ "$verdict" = PASS ]
}

if [ "${1:-}" = "--check" ]; then
  "$VM" --check || true
  echo "state: $STATE; results: $OUT; build: $BUILD; ports: ssh $QNX_VM_SSH_PORT, gateway $QNX_VM_GATEWAY_PORT"
  exit 0
fi
if [ "${1:-}" = "--collect" ]; then
  [ -f "$STATE/serial.log" ] || fail "no $STATE/serial.log"
  tr -d '\r' < "$STATE/serial.log" | sed 's/[[:space:]]*$//' > "$OUT/console.txt" # line ends trimmed
  "$VM" --stop >/dev/null 2>&1 || true
  summarize "" ""
  exit $?
fi

mkdir -p "$OUT" "$STATE/image/local/snippets"
echo "== build (host tests run first)"
XM125_OUT="$BUILD/xm125" "$PKG/xm125/build.sh" > "$OUT/build_xm125.log" 2>&1 || { tail -20 "$OUT/build_xm125.log"; fail "xm125 build"; }
RP1_UART_OUT="$BUILD/rp1-uart" "$PKG/rp1-uart/build.sh" > "$OUT/build_rp1_uart.log" 2>&1 || { tail -20 "$OUT/build_rp1_uart.log"; fail "rp1-uart build"; }
grep -hE 'test_xm125:|pty end-to-end|record and replay|rp1-uart host checks|self-test' "$OUT/build_xm125.log" "$OUT/build_rp1_uart.log"
B="$BUILD/xm125/x86_64" R="$BUILD/rp1-uart/x86_64"
(cd "$BUILD" && sha256sum xm125/x86_64/xm125-stream rp1-uart/x86_64/uart-check xm125/host/xm125-emu rp1-uart/host/uart-echo) > "$OUT/binaries.sha256"

echo "== image: /data/qnxdrv and the test run at boot"
# The test runs in its own session (on -d): it replaces the serial driver, and the boot
# script's own console descriptor goes away with the old driver.
cat > "$STATE/qnxdrv-run.sh" <<EOF
# qnx-drivers serial tests (written by code/qnx-drivers/qemu/run-x86-serial.sh)
slay devc-ser8250
sleep 1
# COM1 as the image had it; COM2 and COM3 with a 14.7456 MHz / 16 input clock (921600 = divisor 1).
devc-ser8250 -e -b115200 0x3f8,4 -E -c14745600/16 -b115200 -f 0x2f8,3 0x3e8,5 &
waitfor /dev/ser1 30
waitfor /dev/ser2 30
waitfor /dev/ser3 30
on -d -t /dev/ser1 ksh -l
exec > /dev/ser1 2>&1
echo "QNXDRV-SER-AFTER \$(ls /dev/ser* | tr '\n' ' ')"
echo "QNXDRV-DRIVER \$(pidin arg | grep devc-ser8250 | grep -v grep)"
echo "QNXDRV-STTY-SER2 \$(stty < /dev/ser2 | tr '\n' ' ')"
echo "QNXDRV-TIME start \$(date +%s)"
echo "QNXDRV-READY \$(uname -a)"
cd /data/qnxdrv
echo "QNXDRV-STEP uart-check without flow control"
./uart-check -d /dev/ser3 -b 921600 --bytes $LOOP_BYTES --timeout-ms 1200000 --no-rate
echo "QNXDRV-STEP uart-check with RTS/CTS"
./uart-check -d /dev/ser3 -b 921600 --flow --bytes $LOOP_BYTES --timeout-ms 1200000 --no-rate
echo "QNXDRV-TIME uart \$(date +%s)"
echo "QNXDRV-STEP xm125-stream"
./xm125-stream -d /dev/ser2 -b 921600 -n $FRAMES $SESSION || {
  echo "QNXDRV-STEP xm125-stream again without break and flow control (diagnosis only)"
  ./xm125-stream -d /dev/ser2 -b 921600 -n 3 --no-break --no-rtscts $SESSION
}
echo "QNXDRV-TIME end \$(date +%s)"
echo "QNXDRV-DONE"
EOF
{
  echo "# qnx-drivers serial tests (written by code/qnx-drivers/qemu/run-x86-serial.sh)"
  echo "[type=dir uid=0 gid=0 dperms=0755] qnxdrv"
  echo "[uid=0 gid=0 perms=0755] qnxdrv/xm125-stream=$B/xm125-stream"
  echo "[uid=0 gid=0 perms=0755] qnxdrv/uart-check=$R/uart-check"
  echo "[uid=0 gid=0 perms=0644] qnxdrv/run.sh=$STATE/qnxdrv-run.sh"
} > "$STATE/image/local/snippets/data_files.custom"
cat > "$STATE/image/local/snippets/post_start.custom" <<EOF
# qnx-drivers serial tests (written by code/qnx-drivers/qemu/run-x86-serial.sh)
echo "---> qnxdrv: serial tests (own session; the serial driver restarts)"
on -d ksh /data/qnxdrv/run.sh > /dev/null 2>&1
EOF

echo "== VM ($STATE, ssh port $QNX_VM_SSH_PORT)"
"$VM" --stop >/dev/null
"$VM" --build-image > "$STATE/build_image.log" 2>&1 || { tail -20 "$STATE/build_image.log"; fail "image"; }
"$VM" --reset-disk >/dev/null
log="$STATE/serial.log"
: > "$log"
# Both far ends connect as soon as QEMU's sockets exist. They run in the state directory and
# name the sockets from there, so the logs they write name no machine's folders.
(cd "$STATE" && exec "$BUILD/xm125/host/xm125-emu" --unix "$(basename "$DUT")" --connect-timeout 300 --line-baud 115200 --keep-going) > "$OUT/emu.out" 2> "$OUT/emu.err" &
emu=$!
(cd "$STATE" && exec "$BUILD/rp1-uart/host/uart-echo" --unix "$(basename "$LOOP")" --idle-exit 100000) > "$OUT/echo.out" 2>&1 &
echo_pid=$!
stop_all() { kill "$emu" "$echo_pid" 2>/dev/null || true; "$VM" --stop >/dev/null 2>&1 || true; }
t0=$(date +%s)
"$VM" --start || { stop_all; fail "boot"; }

wait_line() { # pattern seconds
  local t=0
  until tr -d '\r' < "$log" | grep -qaE "$1"; do
    t=$((t + 5))
    [ $t -lt "$2" ] || return 1
    sleep 5
  done
}
wait_line 'QNXDRV-DONE' "$TIMEOUT_S" || echo "no QNXDRV-DONE on the console after $TIMEOUT_S s (see $log)"
t1=$(date +%s)
tr -d '\r' < "$log" | sed 's/[[:space:]]*$//' > "$OUT/console.txt" # line ends trimmed
stop_all
wait "$emu" 2>/dev/null || true
wait "$echo_pid" 2>/dev/null || true

summarize "$t0" "$t1"
