#!/usr/bin/env bash
# Build Vigil crates for QNX SDP 8.0 with Rust's QNX 8.0 targets
# (x86_64-pc-qnx, aarch64-unknown-qnx: tier 3, so nightly + rust-src and
# -Zbuild-std). qcc from the SDP is the linker (the target spec adds
# -Vgcc_nto<arch>_cxx) and the C compiler for build scripts (vigil-ipc's
# message-passing shim is compiled against the real QNX headers).
#
#   code/tools/qnx/build.sh [--target x86_64-pc-qnx|aarch64-unknown-qnx] [--debug] [cargo args…]
#   code/tools/qnx/build.sh --check     verify the SDP, nightly, rust-src and qcc; builds nothing
#   code/tools/qnx/build.sh --print-out print the directory the binaries land in
#   code/tools/qnx/build.sh --tests [--target …] [cargo args…]   build test binaries to run
#       on QNX (cargo test --no-run); cargo prints each one's path ("Executable …")
#
# Default: release build of -p vigil-nodes for x86_64-pc-qnx (the QEMU image's arch).
set -euo pipefail

SDP_DIR="${SDP_DIR:-$HOME/qnx800}"
CODE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TARGET="x86_64-pc-qnx"
PROFILE="release"
mode="build"
cargo_args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --target) TARGET="$2"; shift ;;
    --debug) PROFILE="debug" ;;
    --check) mode="check" ;;
    --print-out) mode="print-out" ;;
    --tests) mode="tests" ;;
    -h|--help) sed -n '2,14p' "$0"; exit 0 ;;
    *) cargo_args+=("$1") ;;
  esac
  shift
done
[ ${#cargo_args[@]} -gt 0 ] || cargo_args=(-p vigil-nodes)

case "$TARGET" in
  x86_64-pc-qnx) VARIANT="gcc_ntox86_64"; AR_BIN="ntox86_64-ar" ;;
  aarch64-unknown-qnx) VARIANT="gcc_ntoaarch64le"; AR_BIN="ntoaarch64-ar" ;;
  *) echo "ERROR: unsupported --target $TARGET" >&2; exit 1 ;;
esac

if [ "$mode" = "print-out" ]; then
  echo "$CODE_DIR/target/$TARGET/$PROFILE"
  exit 0
fi

fail() { echo "ERROR: $*" >&2; exit 1; }
[ -f "$SDP_DIR/qnxsdp-env.sh" ] || fail "QNX SDP not found at $SDP_DIR (run code/tools/qnx_setup.sh)"
# shellcheck disable=SC1091
source "$SDP_DIR/qnxsdp-env.sh" >/dev/null
command -v qcc >/dev/null || fail "qcc not on PATH after sourcing qnxsdp-env.sh"
command -v "$AR_BIN" >/dev/null || fail "$AR_BIN not on PATH"
RUSTUP="${RUSTUP:-$HOME/.cargo/bin/rustup}"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
"$RUSTUP" run nightly rustc --print target-list | grep -qx "$TARGET" || fail "nightly rustc does not know $TARGET"
"$RUSTUP" component list --toolchain nightly --installed | grep -q '^rust-src' || fail "rust-src missing: rustup component add rust-src --toolchain nightly"

if [ "$mode" = "check" ]; then
  echo "sdp: $SDP_DIR (QNX_TARGET=$QNX_TARGET)"
  echo "qcc: $(command -v qcc), variant -V$VARIANT"
  echo "rust: $("$RUSTUP" run nightly rustc --version), target $TARGET, rust-src installed"
  echo "check: OK"
  exit 0
fi

tvar="${TARGET//-/_}"
TVAR="$(printf '%s' "$tvar" | tr '[:lower:]' '[:upper:]')"
export "CC_$tvar=qcc" "CXX_$tvar=q++" "CFLAGS_$tvar=-V$VARIANT" "CXXFLAGS_$tvar=-V${VARIANT}_cxx" "AR_$tvar=$AR_BIN"
export "CARGO_TARGET_${TVAR}_LINKER=qcc"
profile_flag=(--release)
[ "$PROFILE" = "debug" ] && profile_flag=()
cd "$CODE_DIR"
# DEP-02: what this builds for the device must not resolve the simulator's sim-checkpoint
# feature (the product crates' state export, turned on only by vigil-world / vigil-wing).
# The same packages, as this invocation resolves them (tools/provenance/feature_firewall.py).
firewall_pkgs=()
for ((k = 0; k < ${#cargo_args[@]}; k++)); do
  case "${cargo_args[$k]}" in
    -p|--package) firewall_pkgs+=(-p "${cargo_args[$((k + 1))]}") ;;
    -p*) firewall_pkgs+=(-p "${cargo_args[$k]#-p}") ;;
  esac
done
[ ${#firewall_pkgs[@]} -gt 0 ] || fail "name the packages to build with -p (the feature firewall checks them)"
python3 "$CODE_DIR/../tools/provenance/feature_firewall.py" --cargo "$CARGO" --manifest "$CODE_DIR/Cargo.toml" "${firewall_pkgs[@]}" \
  || fail "the build would ship sim-checkpoint (DEP-02)"
command="build"
[ "$mode" = "tests" ] && command="test --no-run"
# shellcheck disable=SC2086  # "test --no-run" is two words
exec "$CARGO" +nightly $command -Zbuild-std=std,panic_abort --target "$TARGET" "${profile_flag[@]}" "${cargo_args[@]}"
