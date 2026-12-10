#!/usr/bin/env bash
# One-time install of QNX SDP 8.0 (QNX Everywhere, free non-commercial licence)
# on this Ubuntu 24.04 host, following QNX's official documents:
#   - QNX Software Center unattended install (qnx.com docs, qsc inst_larg_org):
#       qnx-setup-lin.run force-override disable-auto-start agree-to-license-terms <dir>
#       qnxsoftwarecenter_clt -syncLicenseKeys -activateAll / -mirrorBaseline <id> /
#       -destination <dir> -installBaseline <id> / -installPackage <id,id>
#     (option names as printed by `qnxsoftwarecenter_clt -help`, QSC 2.0.4;
#      -mirror is deprecated there in favour of -mirrorBaseline)
#   - QEMU quick-start image (qnx.com docs, qnxeverywhere target_images/qsti_qemu):
#       package com.qnx.qnx800.quickstart.qemu, then unpack_qemu_image.sh,
#       source qnxsdp-env.sh, mkqnximage --run
#
# Usage:
#   bash code/tools/qnx_setup.sh [--user EMAIL] [--password-file FILE] <qnx-setup-*.run>
# Without --user / --password-file it asks (the password is not echoed). The
# e-mail is cleaned of invisible characters (a paste can carry them; QNX then
# rejects the login). Steps that already succeeded are skipped on a rerun.
# Get the installer (.run) from https://www.qnx.com/download/group.html?programid=29178
# while logged in to myQNX.
#
# Modes:
#   --check      verify prerequisites and this script's syntax; installs nothing
#   --dry-run    print every command with the password masked; installs nothing
#
# Note: QNX's documented method passes the password as a command-line flag,
# so it is briefly visible in this machine's process list while each command runs.

set -euo pipefail

QSC_DIR="${QSC_DIR:-$HOME/qnxinstall}"
SDP_DIR="${SDP_DIR:-$HOME/qnx800}"
BASELINE="com.qnx.qnx800"
MIRROR_BASELINE="qnx800"
PACKAGES="com.qnx.qnx800.quickstart.qemu,com.qnx.qnx800.quickstart.rpi5"

mode="install"
installer=""
user_arg=""
password_file=""
while [ $# -gt 0 ]; do
  case "$1" in
    --check) mode="check" ;;
    --dry-run) mode="dry-run" ;;
    --user) user_arg="${2:-}"; shift ;;
    --password-file) password_file="${2:-}"; shift ;;
    -h|--help) sed -n '2,28p' "$0"; exit 0 ;;
    *) installer="$1" ;;
  esac
  shift
done

fail() { echo "ERROR: $*" >&2; exit 1; }

check_prereqs() {
  local ok=0
  bash -n "$0" || ok=1
  . /etc/os-release
  case "$VERSION_ID" in 22.04|24.04) echo "host: Ubuntu $VERSION_ID (supported by QNX SDP 8.0.6)";;
    *) echo "WARN: host Ubuntu $VERSION_ID is not listed by QNX (22.04/24.04)"; ok=1;; esac
  command -v qemu-system-x86_64 >/dev/null && echo "qemu: $(qemu-system-x86_64 --version | head -1)" || { echo "MISSING: qemu-system-x86_64"; ok=1; }
  command -v curl >/dev/null || { echo "MISSING: curl"; ok=1; }
  if curl -fsSL https://www.qnx.com/download/download/37277/helloworld.txt 2>/dev/null | grep -qiE "hello,? world"; then
    echo "network: www.qnx.com reachable (QNX connectivity test)"
  else
    echo "WARN: QNX connectivity test failed (proxy?)"; ok=1
  fi
  [ -x "$QSC_DIR/qnxsoftwarecenter/qnxsoftwarecenter_clt" ] && echo "note: QNX Software Center already installed in $QSC_DIR"
  [ -f "$SDP_DIR/qnxsdp-env.sh" ] && echo "note: SDP already installed in $SDP_DIR"
  return $ok
}

run() {
  # Print the command with the password masked, then run it unless dry-run.
  local shown=()
  for x in "$@"; do
    case "$x" in -myqnx.password=*) shown+=("-myqnx.password=******") ;; *) shown+=("$x") ;; esac
  done
  echo "+ ${shown[*]}"
  [ "$mode" = "dry-run" ] || "$@"
}

# Printable ASCII only: a pasted e-mail can carry zero-width or replacement characters.
clean_ascii() { printf '%s' "$1" | LC_ALL=C tr -cd '\041-\176'; }

if [ "$mode" = "check" ]; then
  check_prereqs && { echo "check: OK"; exit 0; } || { echo "check: problems listed above"; exit 1; }
fi

[ -n "$installer" ] || fail "give the path of the QNX Software Center installer (.run); see --help"
[ "$mode" = "dry-run" ] || [ -f "$installer" ] || fail "installer not found: $installer"

if [ "$mode" = "dry-run" ]; then
  MYQNX_USER="you@example.com"; MYQNX_PASSWORD="x"
else
  raw_user="${user_arg:-${MYQNX_USER:-}}"
  [ -n "$raw_user" ] || read -r -p "myQNX user (e-mail): " raw_user
  MYQNX_USER="$(clean_ascii "$raw_user")"
  [ "$MYQNX_USER" = "$raw_user" ] || echo "note: removed $(( ${#raw_user} - ${#MYQNX_USER} )) invisible character(s) from the e-mail"
  [[ "$MYQNX_USER" =~ ^[^@]+@[^@]+\.[^@]+$ ]] || fail "not an e-mail address: '$MYQNX_USER'"
  if [ -n "$password_file" ]; then
    [ -r "$password_file" ] || fail "cannot read --password-file $password_file"
    IFS= read -r MYQNX_PASSWORD < "$password_file" || true
  elif [ -z "${MYQNX_PASSWORD:-}" ]; then
    read -r -s -p "myQNX password: " MYQNX_PASSWORD; echo
  fi
  [ -n "$MYQNX_PASSWORD" ] || fail "empty password"
fi
CRED=(-myqnx.user="$MYQNX_USER" -myqnx.password="$MYQNX_PASSWORD")
CLT="$QSC_DIR/qnxsoftwarecenter/qnxsoftwarecenter_clt"

# 1. QNX Software Center (skipped when already installed).
if [ "$mode" = "dry-run" ] || [ ! -x "$CLT" ]; then
  run chmod a+x "$installer"
  run "$installer" force-override disable-auto-start agree-to-license-terms "$QSC_DIR"
else
  echo "skip: QNX Software Center already in $QSC_DIR"
fi

# 2. Licences first: this is also the login check, so a bad login stops here with a clear message.
run "$CLT" -syncLicenseKeys "${CRED[@]}" -activateAll -listLicenseKeys \
  || fail "myQNX login or licence sync failed: check the e-mail/password and that the account has the QNX Everywhere licence"

# 3. Repository metadata for the 8.0 baseline only.
run "$CLT" -mirrorBaseline "$MIRROR_BASELINE" "${CRED[@]}"

# 4. SDP baseline (skipped when already installed), then the quick-start images.
if [ "$mode" = "dry-run" ] || [ ! -f "$SDP_DIR/qnxsdp-env.sh" ]; then
  run "$CLT" -cleanInstall -destination "$SDP_DIR" -installBaseline "$BASELINE" "${CRED[@]}"
else
  echo "skip: SDP already in $SDP_DIR"
fi
run "$CLT" "${CRED[@]}" -destination "$SDP_DIR" -installPackage "$PACKAGES"

if [ "$mode" != "dry-run" ]; then
  unset MYQNX_PASSWORD CRED
  if [ -x "$SDP_DIR/images/qemu/unpack_qemu_image.sh" ]; then
    (cd "$SDP_DIR/images/qemu" && ./unpack_qemu_image.sh)
  else
    echo "note: $SDP_DIR/images/qemu/unpack_qemu_image.sh not found; check the quick-start package installed"
  fi
  [ -f "$SDP_DIR/qnxsdp-env.sh" ] && echo "done: source $SDP_DIR/qnxsdp-env.sh" || echo "WARN: $SDP_DIR/qnxsdp-env.sh missing"
fi
