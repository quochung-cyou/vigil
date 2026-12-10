#!/usr/bin/env bash
# Run files on QNX SDP 8.0 in QEMU and print what they print: a one-shot image.
#
# The image is vm.sh's mkqnximage build with FILE... in /data/run and a startup
# that runs CMD there (ksh, once the system is up), printing its output between
# VIGIL-RUN-BEGIN and "VIGIL-RUN-END <exit status>" on the serial console. The
# console is the channel, as in hil.sh: in this image ssh-keygen (host keys at
# first boot) ends with a memory fault under TCG, so sshd does not start and
# vm.sh --ssh and --copy do not reach it (docs/QNX.md, "The VM"). It boots in
# its own state directory with its own ports and one vCPU
# by default, so a VM of hil.sh keeps running beside it.
#
#   code/tools/qnx/qnx_run.sh --name NAME [--timeout S] [--dry-run] FILE... -- CMD
#     NAME       state directory code/target/qnx-run/NAME (or QNX_RUN_STATE)
#     FILE...    copied to /data/run (basenames must differ), mode 0755
#     CMD        one ksh command line, run in /data/run
#     --dry-run  write and print the image's file list and startup, build nothing
#
# Prints the command's output; exits with its status (2 for a usage error,
# 1 if the VM does not reach the end marker). QNX_VM_CPUS (default 1),
# QNX_VM_SSH_PORT (2249) and QNX_VM_GATEWAY_PORT (7721) pass through to vm.sh.
set -euo pipefail

CODE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VM="$CODE_DIR/tools/qnx/vm.sh"
BEGIN="VIGIL-RUN-BEGIN"
END="VIGIL-RUN-END"

usage() { sed -n '13,21p' "$0" >&2; exit 2; }
name=""; timeout=2700; dry=0; files=()
while [ $# -gt 0 ]; do
  case "$1" in
    --name) name="${2:-}"; shift ;;
    --timeout) timeout="${2:-}"; shift ;;
    --dry-run) dry=1 ;;
    -h|--help) usage ;;
    --) shift; break ;;
    *) files+=("$1") ;;
  esac
  shift
done
cmd="$*"
[ -n "$name" ] && [ -n "$cmd" ] && [ ${#files[@]} -gt 0 ] || usage
case "$name" in *[!A-Za-z0-9._-]*) echo "ERROR: --name takes letters, digits, . _ -" >&2; exit 2 ;; esac

declare -A seen=()
for f in "${files[@]}"; do
  [ -f "$f" ] || { echo "ERROR: no such file: $f" >&2; exit 2; }
  b="$(basename "$f")"
  [ -z "${seen[$b]:-}" ] || { echo "ERROR: two files named $b" >&2; exit 2; }
  seen[$b]=1
done

STATE="${QNX_RUN_STATE:-$CODE_DIR/target/qnx-run/$name}"
SNIPPETS="$STATE/image/local/snippets"
mkdir -p "$SNIPPETS"
printf '%s\n' "$cmd" > "$STATE/run.sh"
{
  echo "# Files for code/tools/qnx/qnx_run.sh --name $name"
  echo "[type=dir uid=0 gid=0 dperms=0755] run"
  for f in "${files[@]}"; do
    echo "[uid=0 gid=0 perms=0755] run/$(basename "$f")=$(realpath "$f")"
  done
  echo "[uid=0 gid=0 perms=0755] run/run.sh=$STATE/run.sh"
} > "$SNIPPETS/data_files.custom"
cat > "$SNIPPETS/post_start.custom" <<EOF
# code/tools/qnx/qnx_run.sh --name $name: run.sh once, its output on the console
echo "---> qnx_run: $name"
cd /data/run
echo "$BEGIN"
ksh ./run.sh > /dev/ser1 2>&1
echo "$END \$?"
EOF

if [ "$dry" = 1 ]; then
  echo "== $SNIPPETS/data_files.custom"; cat "$SNIPPETS/data_files.custom"
  echo "== $SNIPPETS/post_start.custom"; cat "$SNIPPETS/post_start.custom"
  echo "== $STATE/run.sh"; cat "$STATE/run.sh"
  exit 0
fi

export QNX_VM_STATE="$STATE"
export QNX_VM_CPUS="${QNX_VM_CPUS:-1}"
export QNX_VM_SSH_PORT="${QNX_VM_SSH_PORT:-2249}"
export QNX_VM_GATEWAY_PORT="${QNX_VM_GATEWAY_PORT:-7721}"
export QNX_VM_READY_MARKER="$END"
export QNX_VM_BOOT_TIMEOUT_S="$timeout"
"$VM" --stop >/dev/null
"$VM" --build-image >/dev/null
"$VM" --reset-disk >/dev/null
started=0
"$VM" --start >&2 && started=1
"$VM" --stop >/dev/null || true
log="$(tr -d '\r' < "$STATE/serial.log")"
out="$(printf '%s\n' "$log" | awk -v b="$BEGIN" -v e="$END" '$0==b{f=1;next} index($0,e" ")==1{exit} f')"
printf '%s\n' "$out"
[ "$started" = 1 ] || exit 1
status="$(printf '%s\n' "$log" | grep -a "^$END " | tail -1 | awk '{print $2}')"
echo "qnx_run: $name exited $status (console: $STATE/serial.log)" >&2
exit "${status:-1}"
