#!/usr/bin/env bash
# Fetch TI's SimpleLink CC13xx/CC26xx SDK and SysConfig from ti.com, the tools the
# E-Call firmware's CC1312R images are built with (code/firmware/ecall/target/).
#
#   tools/devices/fetch_ti.sh            download (if absent), check against the record, unpack/install
#   tools/devices/fetch_ti.sh --check    check the downloads and the installed SDK's licence file
#                                        against their records in docs/devices/sources.json
#   tools/devices/fetch_ti.sh --record   download, unpack/install, and write their records (ids
#                                        ti-cc13xx-cc26xx-sdk, ti-sysconfig) in docs/devices/sources.json:
#                                        each file's sha256 as downloaded, the server's ETag, the
#                                        SDK licence file's sha256
#
# Sources (official, ti.com product pages SIMPLELINK-CC13XX-CC26XX-SDK and SYSCONFIG):
#   SDK 8.33.00.16 (Jun 2026), Linux zip; SysConfig 1.28.2.4845 (Oct 2026), Linux installer.
# Each download goes to its own new directory; nothing from them runs except TI's SysConfig
# installer (unattended, into its own prefix). TI_TOOLS defaults to ~/tools/ti.
#
# The compiler is the Arm GNU toolchain as Ubuntu 24.04 packages it (apt install
# gcc-arm-none-eabi libnewlib-arm-none-eabi binutils-arm-none-eabi). --record also writes
# its record (id arm-none-eabi-ubuntu): each package's installed version and the SHA256 the
# Ubuntu archive index gives for that .deb (the hash apt checked on install); --check
# compares the installed versions with it.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
RECORD="$ROOT/docs/devices/sources.json"
TI_TOOLS="${TI_TOOLS:-$HOME/tools/ti}"
SDK_VER=8_33_00_16
SDK_URL="https://dr-download.ti.com/software-development/software-development-kit-sdk/MD-BPlR3djvTV/8.33.00.16/simplelink_cc13xx_cc26xx_sdk_${SDK_VER}__linux.zip"
SC_VER=1.28.2_4845
SC_URL="https://dr-download.ti.com/software-development/ide-configuration-compiler-or-debugger/MD-nsUM6f7Vvb/1.28.2.4845/sysconfig-${SC_VER}-setup.run"
SDK_ZIP="$TI_TOOLS/download-sdk/$(basename "$SDK_URL")"
SC_RUN="$TI_TOOLS/download-sysconfig/$(basename "$SC_URL")"
SDK_DIR="$TI_TOOLS/simplelink_cc13xx_cc26xx_sdk_${SDK_VER}"
SC_DIR="$TI_TOOLS/sysconfig_${SC_VER}"
LICENCE="$SDK_DIR/license_simplelink_cc13xx_cc26xx_sdk_${SDK_VER}.txt"
TOOLCHAIN="gcc-arm-none-eabi binutils-arm-none-eabi libnewlib-arm-none-eabi"
mode="${1:-fetch}"

# One line per toolchain package: name, installed version, the archive's .deb path and SHA256.
toolchain_facts() {
  for p in $TOOLCHAIN; do
    local v; v=$(dpkg-query -W -f='${Version}' "$p")
    # The first stanza is the installed version's (apt-cache show NAME=VERSION).
    apt-cache show "$p=$v" | awk -v p="$p" -v v="$v" '/^$/{exit} /^Filename:/{f=$2} /^SHA256:/{s=$2} END{print p, v, f, s}'
  done
}

sha() { sha256sum "$1" | cut -d' ' -f1; }
etag() { curl -sI -m 60 "$1" | tr -d '\r' | awk 'tolower($1)=="etag:"{gsub(/"/,"",$2); print $2}'; }
# A field of a record in sources.json, by the record's id (sdk = ti-cc13xx-cc26xx-sdk, sysconfig = ti-sysconfig).
recorded() {
  python3 -c 'import json,sys
ids = {"sdk": "ti-cc13xx-cc26xx-sdk", "sysconfig": "ti-sysconfig"}
src = [s for s in json.load(open(sys.argv[1]))["sources"] if s.get("id") == ids[sys.argv[2]]]
print(src[0][sys.argv[3]] if src else "")' "$RECORD" "$1" "$2"
}

fetch() {
  mkdir -p "$(dirname "$2")"
  if [ ! -s "$2" ]; then
    curl -fL --retry 3 -m 3600 -o "$2.part" "$1"
    mv "$2.part" "$2"
  fi
}

install() {
  [ -d "$SDK_DIR" ] || (mkdir -p "$TI_TOOLS/unpack-sdk" && cd "$TI_TOOLS/unpack-sdk" && unzip -q "$SDK_ZIP" && mv "simplelink_cc13xx_cc26xx_sdk_${SDK_VER}" "$SDK_DIR")
  [ -x "$SC_DIR/sysconfig_cli.sh" ] || (chmod +x "$SC_RUN" && "$SC_RUN" --mode unattended --prefix "$SC_DIR")
}

check() {
  local ok=1
  for k in sdk sysconfig; do
    local f; f=$([ "$k" = sdk ] && echo "$SDK_ZIP" || echo "$SC_RUN")
    if [ -s "$f" ] && [ "$(sha "$f")" = "$(recorded "$k" sha256)" ]; then echo "ok      $f"; else echo "DIFFERS $f"; ok=0; fi
  done
  if [ -s "$LICENCE" ] && [ "$(sha "$LICENCE")" = "$(recorded sdk licenceSha256)" ]; then echo "ok      $LICENCE"; else echo "DIFFERS $LICENCE"; ok=0; fi
  if [ -x "$SC_DIR/sysconfig_cli.sh" ]; then echo "ok      $SC_DIR/sysconfig_cli.sh"; else echo "MISSING $SC_DIR/sysconfig_cli.sh"; ok=0; fi
  for p in $TOOLCHAIN; do
    local have want
    have=$(dpkg-query -W -f='${Version}' "$p" 2>/dev/null || true)
    want=$(python3 -c 'import json,sys
src = [s for s in json.load(open(sys.argv[1]))["sources"] if s.get("id") == "arm-none-eabi-ubuntu"]
print(src[0]["packages"].get(sys.argv[2], {}).get("version", "") if src else "")' "$RECORD" "$p")
    if [ -n "$have" ] && [ "$have" = "$want" ]; then echo "ok      $p $have"; else echo "DIFFERS $p installed '$have', recorded '$want'"; ok=0; fi
  done
  echo "check: $([ $ok = 1 ] && echo OK || echo FAIL)"
  [ $ok = 1 ]
}

case "$mode" in
  --check)
    [ -f "$RECORD" ] || { echo "FAIL: $RECORD missing" >&2; exit 1; }
    check
    ;;
  --record)
    fetch "$SDK_URL" "$SDK_ZIP"
    fetch "$SC_URL" "$SC_RUN"
    install
    python3 -c '
import json, sys
a = sys.argv[1:]
records = [
    {"id": "ti-cc13xx-cc26xx-sdk",
     "title": "TI SimpleLink CC13xx/CC26xx SDK (SimpleLink Low Power F2) 8.33.00.16, Linux zip",
     "url": a[1], "sha256": a[2], "serverEtag": a[3],
     "licence": "TI Limited License (royalty-free, with TI devices; BSD-style source terms): " + a[4], "licenceSha256": a[5],
     "tool": "tools/devices/fetch_ti.sh",
     "usedFor": "RF, UART2, GPIO, NVS drivers, FreeRTOS, the narrowband PHY settings (code/firmware/ecall/target)"},
    {"id": "ti-sysconfig",
     "title": "TI SysConfig 1.28.2.4845, Linux installer",
     "url": a[6], "sha256": a[7], "serverEtag": a[8],
     "tool": "tools/devices/fetch_ti.sh",
     "usedFor": "generates the radio, driver and FreeRTOS configuration of the CC1312R images (code/firmware/ecall/target/*.syscfg)"},
]
packages = {}
for line in a[9].strip().splitlines():
    name, version, filename, sha256 = line.split()
    packages[name] = {"version": version, "debFile": filename, "sha256": sha256}
records.append(
    {"id": "arm-none-eabi-ubuntu",
     "title": "Arm GNU Toolchain 13.2.Rel1 (arm-none-eabi-gcc 13.2.1) with newlib 4.4.0, Ubuntu 24.04 (noble/universe) packages",
     "url": "http://archive.ubuntu.com/ubuntu/ (noble/universe), installed with apt",
     "packages": packages,
     "note": "sha256 is the hash of each .deb in the Ubuntu archive index, which apt verified on install",
     "tool": "tools/devices/fetch_ti.sh",
     "usedFor": "cross-compiles the E-Call firmware: the Cortex-M4 test image on QEMU and both CC1312R images (code/firmware/ecall)"})
doc = json.load(open(a[0]))
ids = {r["id"] for r in records}
doc["sources"] = [s for s in doc["sources"] if s.get("id") not in ids] + records
with open(a[0], "w") as f:
    f.write(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")
' "$RECORD" "$SDK_URL" "$(sha "$SDK_ZIP")" "$(etag "$SDK_URL")" "$(basename "$LICENCE")" "$(sha "$LICENCE")" \
      "$SC_URL" "$(sha "$SC_RUN")" "$(etag "$SC_URL")" "$(toolchain_facts)"
    echo "wrote $RECORD"
    check
    ;;
  fetch)
    [ -f "$RECORD" ] || { echo "ERROR: no $RECORD (run --record once)" >&2; exit 1; }
    fetch "$SDK_URL" "$SDK_ZIP"
    fetch "$SC_URL" "$SC_RUN"
    [ "$(sha "$SDK_ZIP")" = "$(recorded sdk sha256)" ] || { echo "ERROR: $SDK_ZIP differs from the record" >&2; exit 1; }
    [ "$(sha "$SC_RUN")" = "$(recorded sysconfig sha256)" ] || { echo "ERROR: $SC_RUN differs from the record" >&2; exit 1; }
    install
    check
    ;;
  *) echo "usage: $0 [--check | --record]" >&2; exit 2 ;;
esac
