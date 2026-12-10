#!/usr/bin/env bash
# A headless QNX SDP 8.0 VM in QEMU for running the Vigil nodes.
#
# The image is built from the installed SDP with QNX's own mkqnximage
# (--type=qemu, no graphics, our SSH key for root), and booted with the
# machine, disk and RNG arguments of mkqnximage/qemu/runimage, except
# networking: user-mode NAT with SSH and the Vigil gateway port forwarded to
# localhost instead of a host bridge, so no root is needed on the host. The
# VM runs on a copy-on-write overlay, so --reset-disk restores the built image.
#
#   code/tools/qnx/vm.sh --check            prerequisites; changes nothing
#   code/tools/qnx/vm.sh --check-paths      the state dir's QEMU socket paths fit (<= 107 bytes)
#   code/tools/qnx/vm.sh --self-test        the socket-path rule; starts nothing
#   code/tools/qnx/vm.sh --build-image      build the QNX image with mkqnximage (state dir/image)
#   code/tools/qnx/vm.sh --start            boot (or report it is running) and wait for SSH
#   code/tools/qnx/vm.sh --status           running? reachable? uname
#   code/tools/qnx/vm.sh --stop             sync the file systems, then quit QEMU
#   code/tools/qnx/vm.sh --reset-disk       recreate the overlay (VM must be stopped)
#   code/tools/qnx/vm.sh --ssh CMD…         run a command in the VM
#   code/tools/qnx/vm.sh --copy SRC… DEST   copy host files into the VM (scp)
#   code/tools/qnx/vm.sh --fetch SRC DEST   copy a VM file to the host
#   code/tools/qnx/vm.sh --console-send TEXT type a line on the serial console
#   code/tools/qnx/vm.sh --console-tail [N] last N lines of the serial console
#   code/tools/qnx/vm.sh --accel            the accelerator --start uses: kvm, else tcg
#
# Another image (e.g. the SDP's quick-start, images/qemu/qemu/output) can be
# booted with QNX_VM_IMAGE=<dir with ifs.bin and disk-qemu.vmdk> and
# QNX_VM_USER=<user>. Without /dev/kvm QEMU runs in TCG emulation: exact
# behaviour, slower than hardware. QNX_VM_QEMU_EXTRA adds QEMU arguments
# (split on spaces), e.g. a second serial port backed by a host socket for
# the device tests in code/qnx-drivers/qemu.
set -euo pipefail

SDP_DIR="${SDP_DIR:-$HOME/qnx800}"
CODE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
STATE="${QNX_VM_STATE:-$CODE_DIR/target/qnx-vm}"
IMG_DIR="${QNX_VM_IMAGE:-$STATE/image/output}"
SSH_PORT="${QNX_VM_SSH_PORT:-2229}"
GW_PORT="${QNX_VM_GATEWAY_PORT:-7701}"
CPUS="${QNX_VM_CPUS:-4}"
RAM="${QNX_VM_RAM:-2G}"
VM_USER="${QNX_VM_USER:-root}"
MAC="52:54:00:56:49:47"
# CPU model under TCG emulation (no KVM): a named, conservative model.
TCG_CPU="${QNX_VM_TCG_CPU:-Haswell-noTSX-IBRS}"
# Console line that means the VM is up (the Vigil image prints it once its nodes run).
READY_MARKER="${QNX_VM_READY_MARKER:-VIGIL-READY}"
# How long --start waits for READY_MARKER. Under TCG on a host shared with
# other jobs, booting to READY took 11-15 min at load average 80-100
# (2026-11-12), so the default leaves room; a dead QEMU still fails at once.
BOOT_TIMEOUT_S="${QNX_VM_BOOT_TIMEOUT_S:-2700}"

fail() { echo "ERROR: $*" >&2; exit 1; }
pid_alive() { [ -f "$STATE/qemu.pid" ] && kill -0 "$(cat "$STATE/qemu.pid")" 2>/dev/null; }

# QEMU's serial console and monitor are Unix sockets in $STATE. A socket's
# path goes in sockaddr_un.sun_path, 108 bytes on Linux with its terminating
# NUL, so at most 107 bytes of path (unix(7)). QEMU refuses a longer one
# ("UNIX socket path '…' is too long"): a 117-byte path under a deep worktree
# did so on 2026-11-14, after the image build. --check and --start test it
# first, and --check-paths alone, for a caller to run before it builds anything.
SUN_PATH_MAX=107
SOCKETS=(serial.sock monitor.sock)
# Each of state dir $1's socket paths that is too long, with its length in
# bytes (not characters); status 1 if there is one.
long_sockets() {
  local s p n bad=0
  for s in "${SOCKETS[@]}"; do
    p="$1/$s"
    n=$(printf '%s' "$p" | LC_ALL=C wc -c)
    if [ "$n" -gt "$SUN_PATH_MAX" ]; then
      echo "TOO LONG: $p ($n bytes; a Unix socket path holds at most $SUN_PATH_MAX): set a shorter QNX_VM_STATE"
      bad=1
    fi
  done
  return $bad
}
# KVM when /dev/kvm is writable; otherwise TCG, QEMU's emulation: exact
# behaviour, but every guest instruction is translated, so wall time is not
# target time (hil.sh records which one a run used).
accel_mode() { if [ -w /dev/kvm ]; then echo kvm; else echo tcg; fi; }
ssh_opts=(-o StrictHostKeyChecking=accept-new -o UserKnownHostsFile="$STATE/known_hosts"
  -o ConnectTimeout=5 -o BatchMode=yes -o IdentitiesOnly=yes -i "$STATE/id_ed25519")
vm_ssh() { ssh -p "$SSH_PORT" "${ssh_opts[@]}" "$VM_USER@127.0.0.1" "$@"; }

ensure_key() {
  mkdir -p "$STATE"
  [ -f "$STATE/id_ed25519" ] || ssh-keygen -q -t ed25519 -N '' -C vigil-qnx-vm -f "$STATE/id_ed25519"
}

check() {
  local ok=0
  command -v qemu-system-x86_64 >/dev/null && echo "qemu: $(qemu-system-x86_64 --version | head -1)" || { echo "MISSING: qemu-system-x86_64"; ok=1; }
  command -v qemu-img >/dev/null || { echo "MISSING: qemu-img"; ok=1; }
  [ -f "$SDP_DIR/qnxsdp-env.sh" ] || { echo "MISSING: QNX SDP at $SDP_DIR"; ok=1; }
  for f in ifs.bin disk-qemu.vmdk; do
    [ -f "$IMG_DIR/$f" ] || { echo "MISSING: $IMG_DIR/$f (run --build-image)"; ok=1; }
  done
  [ "$(accel_mode)" = kvm ] && echo "accel: kvm" || echo "accel: tcg (no writable /dev/kvm: emulated, slower)"
  long_sockets "$STATE" || ok=1
  if ! pid_alive; then
    for p in "$SSH_PORT" "$GW_PORT"; do
      if nc -z 127.0.0.1 "$p" 2>/dev/null; then echo "BUSY: localhost:$p already in use"; ok=1; fi
    done
  fi
  echo "image: $IMG_DIR; state: $STATE; ports: ssh $SSH_PORT, gateway $GW_PORT; login: $VM_USER"
  return $ok
}

build_image() {
  ensure_key
  mkdir -p "$STATE/image"
  # shellcheck disable=SC1091
  source "$SDP_DIR/qnxsdp-env.sh" >/dev/null
  # Files and startup commands for the image come from $STATE/image/local/snippets
  # (data_files.custom, post_start.custom), written by code/tools/qnx/hil.sh.
  (cd "$STATE/image" && mkqnximage --noprompt --type=qemu --arch=x86_64 --graphics=no \
    --ssh-ident="$STATE/id_ed25519.pub" --hostname=vigil-qnx --cpu="$CPUS" --ram="$RAM" \
    --data-size=2000 --macaddr="$MAC" --build)
  [ -f "$STATE/image/output/ifs.bin" ] || fail "mkqnximage produced no output/ifs.bin"
  echo "image built: $STATE/image/output"
}

make_overlay() {
  mkdir -p "$STATE"
  qemu-img create -q -f qcow2 -F vmdk -b "$IMG_DIR/disk-qemu.vmdk" "$STATE/overlay.qcow2"
}

start() {
  check >/dev/null || { check; fail "prerequisites"; }
  ensure_key
  if pid_alive; then
    echo "running (pid $(cat "$STATE/qemu.pid"))"
  else
    [ -f "$STATE/overlay.qcow2" ] || make_overlay
    local accel=(-cpu "$TCG_CPU")
    [ "$(accel_mode)" = kvm ] && accel=(--enable-kvm --cpu host)
    local extra=()
    # shellcheck disable=SC2206
    [ -n "${QNX_VM_QEMU_EXTRA:-}" ] && extra=($QNX_VM_QEMU_EXTRA)
    qemu-system-x86_64 -smp "$CPUS" "${accel[@]}" -m "$RAM" "${extra[@]}" \
      -kernel "$IMG_DIR/ifs.bin" \
      -drive file="$STATE/overlay.qcow2",if=ide,id=drv0 \
      -netdev user,id=net0,hostfwd=tcp:127.0.0.1:"$SSH_PORT"-:22,hostfwd=tcp:127.0.0.1:"$GW_PORT"-:"$GW_PORT" \
      -device virtio-net-pci,netdev=net0,mac="$MAC" \
      -object rng-random,filename=/dev/urandom,id=rng0 -device virtio-rng-pci,rng=rng0 \
      -vga none -display none \
      -chardev socket,id=ser0,path="$STATE/serial.sock",server=on,wait=off,logfile="$STATE/serial.log",logappend=off \
      -serial chardev:ser0 \
      -monitor unix:"$STATE/monitor.sock",server,nowait \
      -pidfile "$STATE/qemu.pid" -daemonize
    echo "booting (pid $(cat "$STATE/qemu.pid")); serial log: $STATE/serial.log"
  fi
  # Ready when the console shows READY_MARKER (the image's own startup prints it).
  local t=0
  until tr -d '\r' < "$STATE/serial.log" 2>/dev/null | grep -qF "$READY_MARKER"; do
    pid_alive || fail "QEMU exited (see $STATE/serial.log)"
    t=$((t + 5))
    [ $t -lt "$BOOT_TIMEOUT_S" ] || fail "'$READY_MARKER' not on the console after $BOOT_TIMEOUT_S s (see $STATE/serial.log)"
    # Every 5 min, where the boot is (a slow boot and a stuck one look alike otherwise).
    [ $((t % 300)) -ne 0 ] || echo "still booting after ${t} s: $(tr -d '\r' < "$STATE/serial.log" | grep -av '^\s*$' | tail -n 1)"
    sleep 5
  done
  echo "ready after ~${t} s: $(tr -d '\r' < "$STATE/serial.log" | grep -F "$READY_MARKER" | tail -1)"
}

stop() {
  pid_alive || { echo "not running"; return 0; }
  # The pid, read once: QEMU removes its pid file as it quits, so the file can be
  # gone before a fallback reads it ("cat: …/qemu.pid: No such file", 2026-11-14),
  # and only the process itself says whether QEMU has exited.
  local pid
  pid=$(cat "$STATE/qemu.pid")
  vm_ssh sync 2>/dev/null || true
  printf 'quit\n' | timeout 5 nc -U "$STATE/monitor.sock" >/dev/null 2>&1 || kill "$pid" 2>/dev/null || true
  local t=0
  while kill -0 "$pid" 2>/dev/null && [ $t -lt 20 ]; do sleep 1; t=$((t + 1)); done
  ! kill -0 "$pid" 2>/dev/null || fail "QEMU (pid $pid) did not exit"
  echo "stopped"
}

status() {
  if pid_alive; then
    echo "running (pid $(cat "$STATE/qemu.pid"))"
    vm_ssh 'uname -a' || echo "not reachable over ssh yet"
  else
    echo "not running"
  fi
}

# The socket-path rule at its boundary, on paths made up here (nothing is
# created, no QEMU starts): monitor.sock is the longer name, 13 bytes with its
# slash, so a 94-byte state dir gives a 107-byte path and passes, 95 bytes
# fails; bytes count, not characters; --check and --start refuse a long state
# dir before they touch anything.
self_test() {
  local d94 d95 multi out rc
  d94="/$(printf 'a%.0s' $(seq 93))"
  d95="${d94}b"
  # 93 bytes of ASCII and one 2-byte character: 94 characters, 95 bytes.
  multi="/$(printf 'a%.0s' $(seq 92))é"
  [ "$(printf '%s' "$d94" | LC_ALL=C wc -c)" = 94 ] || fail "self-test: d94 is not 94 bytes"
  long_sockets "$d94" >/dev/null || fail "self-test: a 107-byte socket path was refused"
  out=$(long_sockets "$d95") && fail "self-test: a 108-byte socket path passed"
  [ "$(grep -c 'TOO LONG' <<<"$out")" = 1 ] && grep -q "$d95/monitor.sock (108 bytes" <<<"$out" \
    || fail "self-test: expected only monitor.sock at 108 bytes, got: $out"
  long_sockets "$multi" >/dev/null && fail "self-test: a 94-character, 95-byte state dir passed"
  # Port 1 for both forwards: nothing listens there, so check's busy-port probe
  # connects to no one's VM.
  for mode in --check --start; do
    rc=0; out=$(QNX_VM_STATE="$d95" QNX_VM_SSH_PORT=1 QNX_VM_GATEWAY_PORT=1 "$0" "$mode" 2>&1) || rc=$?
    [ "$rc" != 0 ] && grep -q 'TOO LONG' <<<"$out" || fail "self-test: $mode with a long QNX_VM_STATE: exit $rc: $out"
    ! grep -q 'booting' <<<"$out" || fail "self-test: $mode started QEMU with a long QNX_VM_STATE"
  done
  [ ! -e "$d95" ] || fail "self-test: $d95 was created"
  # --stop on a stand-in VM: a process of this test's own, with its pid file and no
  # monitor socket, so stop falls back to signalling the pid it read, and returns
  # only once that process is gone (in code/target/qnx-vm-stop-self-test).
  local t="$CODE_DIR/target/qnx-vm-stop-self-test" vm
  mkdir -p "$t"
  sleep 60 &
  vm=$!
  echo "$vm" > "$t/qemu.pid"
  out=$(QNX_VM_STATE="$t" QNX_VM_SSH_PORT=1 "$0" --stop 2>&1) || fail "self-test: --stop failed: $out"
  [ "$out" = "stopped" ] || fail "self-test: --stop said: $out"
  ! kill -0 "$vm" 2>/dev/null || fail "self-test: --stop returned while the VM (pid $vm) still runs"
  wait "$vm" 2>/dev/null || true
  echo "self-test: OK"
}

case "${1:-}" in
  --check) check && echo "check: OK" ;;
  --check-paths) long_sockets "$STATE" && echo "socket paths: OK ($STATE, at most $SUN_PATH_MAX bytes each)" ;;
  --self-test) self_test ;;
  --build-image) pid_alive && fail "stop the VM first"; build_image ;;
  --start) start ;;
  --stop) stop ;;
  --status) status ;;
  --reset-disk) pid_alive && fail "stop the VM first"; make_overlay; echo "overlay recreated" ;;
  --ssh) shift; vm_ssh "$@" ;;
  --copy)
    shift; [ $# -ge 2 ] || fail "--copy SRC… DEST"
    dest="${*: -1}"; srcs=("${@:1:$#-1}")
    scp -q -P "$SSH_PORT" "${ssh_opts[@]}" "${srcs[@]}" "$VM_USER@127.0.0.1:$dest" ;;
  --fetch)
    shift; [ $# -eq 2 ] || fail "--fetch SRC DEST"
    scp -q -P "$SSH_PORT" "${ssh_opts[@]}" "$VM_USER@127.0.0.1:$1" "$2" ;;
  --console-send) shift; pid_alive || fail "not running"; printf "%s\r" "$*" | timeout 2 nc -U "$STATE/serial.sock" >/dev/null 2>&1 || true ;;
  --console-tail) tr -d '\r' < "$STATE/serial.log" | tail -n "${2:-40}" ;;
  --accel) accel_mode ;;
  *) sed -n '2,28p' "$0"; exit 2 ;;
esac
