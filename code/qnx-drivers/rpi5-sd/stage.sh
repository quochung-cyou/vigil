#!/usr/bin/env bash
# Put the qnx-drivers boot payload onto a Raspberry Pi 5 SD card that holds the
# QNX SDP 8.0 quick-start image: the FAT boot partition gets
#   onboot                      run by the image's mount_fs.sh after /boot is mounted
#   qnxdrv/start.sh             waits for /data and msix-rp1, brings up the UARTs, devc-serusb
#   qnxdrv/rp1-uart.sh          the bring-up commands (QNX's own drivers)
#   qnxdrv/uarts.conf           which UARTs (edit on any PC)
#   qnxdrv/bin/devc-serusb      from the installed SDP (aarch64le)
#   qnxdrv/bin/xm125-stream     built by xm125/build.sh
#   qnxdrv/bin/uart-check       built by rp1-uart/build.sh
#   qnxdrv/MANIFEST.sha256
#
#   rpi5-sd/stage.sh DEST [--force]   DEST: the mounted boot partition (or any directory);
#                                     an existing different onboot is kept unless --force
#   rpi5-sd/stage.sh --self-test      stage fake binaries into a temporary directory and check
#
# Builds are taken from $QNXDRV_BUILD (default ../build); run xm125/build.sh and
# rp1-uart/build.sh first.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PKG="$(cd "$HERE/.." && pwd)"
BUILD="${QNXDRV_BUILD:-$PKG/build}"
SDP_DIR="${SDP_DIR:-$HOME/qnx800}"

fail() { echo "ERROR: $*" >&2; exit 1; }

stage() { # dest force serusb stream check
  local dest="$1" force="$2" serusb="$3" stream="$4" check="$5"
  for f in "$serusb" "$stream" "$check"; do [ -f "$f" ] || fail "missing $f (build first)"; done
  mkdir -p "$dest/qnxdrv/bin"
  if [ -e "$dest/onboot" ] && ! cmp -s "$dest/onboot" "$HERE/onboot" && [ "$force" != 1 ]; then
    fail "$dest/onboot exists and differs (keep it, or --force to replace it)"
  fi
  cp "$HERE/onboot" "$dest/onboot"
  cp "$HERE/qnxdrv/start.sh" "$dest/qnxdrv/start.sh"
  cp "$PKG/rp1-uart/rp1-uart.sh" "$dest/qnxdrv/rp1-uart.sh"
  [ -e "$dest/qnxdrv/uarts.conf" ] || cp "$HERE/uarts.conf" "$dest/qnxdrv/uarts.conf"
  cp "$serusb" "$dest/qnxdrv/bin/devc-serusb"
  cp "$stream" "$dest/qnxdrv/bin/xm125-stream"
  cp "$check" "$dest/qnxdrv/bin/uart-check"
  (cd "$dest" && sha256sum onboot qnxdrv/start.sh qnxdrv/rp1-uart.sh qnxdrv/uarts.conf qnxdrv/bin/*) > "$dest/qnxdrv/MANIFEST.sha256"
  echo "staged into $dest:"
  cat "$dest/qnxdrv/MANIFEST.sha256"
}

self_test() {
  local t; t="$(mktemp -d)"
  mkdir -p "$t/b"
  for f in devc-serusb xm125-stream uart-check; do printf 'fake %s\n' "$f" > "$t/b/$f"; done
  stage "$t/sd" 0 "$t/b/devc-serusb" "$t/b/xm125-stream" "$t/b/uart-check" > /dev/null
  for f in onboot qnxdrv/start.sh qnxdrv/rp1-uart.sh qnxdrv/uarts.conf qnxdrv/bin/devc-serusb qnxdrv/MANIFEST.sha256; do
    [ -f "$t/sd/$f" ] || fail "self-test: $f not staged"
  done
  (cd "$t/sd" && sha256sum -c --quiet qnxdrv/MANIFEST.sha256) || fail "self-test: manifest"
  sh -n "$t/sd/onboot" && sh -n "$t/sd/qnxdrv/start.sh" && sh -n "$t/sd/qnxdrv/rp1-uart.sh" || fail "self-test: syntax"
  sh "$t/sd/qnxdrv/rp1-uart.sh" --self-test > /dev/null || fail "self-test: rp1-uart.sh"
  # a user's own onboot is kept
  echo "# mine" > "$t/sd/onboot"
  if (stage "$t/sd" 0 "$t/b/devc-serusb" "$t/b/xm125-stream" "$t/b/uart-check") > /dev/null 2>&1; then
    fail "self-test: a different onboot was overwritten without --force"
  fi
  # an edited uarts.conf survives a re-stage
  echo "uart3 --baud 9600" > "$t/sd/qnxdrv/uarts.conf"
  stage "$t/sd" 1 "$t/b/devc-serusb" "$t/b/xm125-stream" "$t/b/uart-check" > /dev/null
  grep -q 'uart3 --baud 9600' "$t/sd/qnxdrv/uarts.conf" || fail "self-test: uarts.conf was replaced"
  echo "self-test: OK ($t)"
}

case "${1:-}" in
  --self-test) self_test ;;
  ""|-h|--help) sed -n '2,20p' "$0"; exit 2 ;;
  *)
    force=0
    [ "${2:-}" = "--force" ] && force=1
    stage "$1" "$force" "$SDP_DIR/target/qnx/aarch64le/sbin/devc-serusb" \
      "$BUILD/xm125/aarch64le/xm125-stream" "$BUILD/rp1-uart/aarch64le/uart-check" ;;
esac
