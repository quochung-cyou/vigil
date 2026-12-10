#!/usr/bin/env bash
# Inventory of the drivers in the QNX SDP 8.0 Raspberry Pi 5 quick-start image, and of
# what the installed SDP ships for aarch64le, from the image itself: the partition
# table, the boot IFS (dumpifs, with its own build files), the system partition (QNX6,
# mounted read-only), the startup scripts that start each driver, the drivers' usage
# text (use), their package tags, and the Pi 5 device tree in the image.
#
#   tools/inventory_rpi5.sh IMAGE OUTDIR [--no-hash]   write OUTDIR/inventory.txt (and the
#                                                      extracted IFS under OUTDIR/ifs)
#   tools/inventory_rpi5.sh --expect OUTDIR             re-check the facts docs/qnx/DRIVERS.md
#                                                      relies on against OUTDIR/inventory.txt
#   tools/inventory_rpi5.sh --self-test                 the partition parser and --expect on a
#                                                      synthetic inventory (no image, no sudo)
#
# Mounting needs `sudo -n mount` (loop, read-only, noexec) and the kernel's vfat and qnx6
# file systems; everything is unmounted on exit. Nothing in the image is executed.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SDP_DIR="${SDP_DIR:-$HOME/qnx800}"
QH="$SDP_DIR/host/linux/x86_64"
QT="$SDP_DIR/target/qnx"
qnxtool() { env QNX_HOST="$QH" QNX_TARGET="$QT" "$QH/usr/bin/$1" "${@:2}"; }

fail() { echo "ERROR: $*" >&2; exit 1; }

# "start sectors" of each partition from `fdisk -l` text on stdin
parse_parts() {
  awk '$1 ~ /img[0-9]+$|\.img[0-9]+$|[0-9]$/ && $2 ~ /^\*?$|^[0-9]+$/ {
         n = ($2 == "*") ? 3 : 2; print $(n), $(n+2), $(n+4) }' | awk 'NF == 3'
}

# The facts DRIVERS.md states; each is a fixed string that must appear in the inventory.
EXPECT=(
  "ifs: proc/boot/devc-serpl011-rpi5"
  "ifs: proc/boot/gpio-rp1"
  "ifs: proc/boot/msix-rp1"
  "ifs: proc/boot/devb-sdmmc-bcm2712"
  "slm: devc-serpl011-rpi5 -e -b115200 -c44236800 -e -F -u10 -D 0x107d001000^2,153"
  "post_startup.sh:27:msix-rp1 --mode=config 43,45"
  "post_startup.sh:45:on -u 0:525 /system/bin/i2c-dwc-rpi5 -p0x1f00074000 -c200000000 -q0xa8 --u1"
  "post_startup.sh:49:msix-rp1 --mode=config 19lll"
  "post_startup.sh:52:on -u 0:524 /system/bin/spi-dwc -c /system/etc/spi.conf"
  "post_startup.sh:210:    sensor -U 521:521 -b external -r /data/share/sensor -c /etc/config/sensor/sensor_rpi5.conf"
  "spi.conf: base=0x1f00050000"
  "spi.conf: irq=179"
  "system: bin/i2c-dwc-rpi5"
  "system: bin/spi-dwc"
  "system: bin/sensor"
  "system: lib/libimx708_external_camera.so.1"
  "system: lib/libsensor_platform_broadcom_rpi5.so.1"
  "system: lib/libcamapi.so.1"
  "system: sbin/io-usb-otg"
  "system: lib/dll/devu-hcd-dwc3-xhci.so"
  "absent: devc-serusb"
  "absent: include/camera/camera_api.h"
  "package: lib/libimx708_external_camera.so.1 PACKAGE=com.qnx.qnx800.target.sf.camera.imx708/0.4.0.00605T202607161227L"
  "package: lib/libcamapi.so.1 PACKAGE=com.qnx.qnx800.target.sf.camapi/0.4.0.00605T202607161227L"
  "dtb: /axi/pcie@1000120000/rp1/serial@30000 interrupts = <0x19 0x4>"
  "dtb: /axi/pcie@1000120000/rp1/serial@38000 interrupts = <0x2b 0x4>"
  "dtb: /axi/pcie@1000120000 ranges = <0x2000000 0x0 0x0 0x1f 0x0 0x0 0xfffffffc 0x43000000 0x4 0x0 0x1c 0x0 0x3 0x0>"
  "dtb: /axi/pcie@1000120000/rp1 ranges = <0xc0 0x40000000 0x2000000 0x0 0x0 0x0 0x410000>"
  "sdp: aarch64le/sbin/devc-serpl011"
  "sdp: aarch64le/sbin/devc-serusb"
  "sdp: aarch64le/usr/lib/libcapture-usb-uvc.so"
  "sdp: aarch64le/lib/libio-spi.a"
  "sdp-absent: startup-qemu-virt"
  "sdp-absent: x86_64/sbin/devc-serpl011"
)

expect_check() { # inventory file
  local bad=0
  for f in "${EXPECT[@]}"; do
    if grep -qxF -- "$f" "$1"; then echo "OK   $f"; else echo "MISS $f"; bad=$((bad + 1)); fi
  done
  echo "${#EXPECT[@]} facts, $bad missing"
  [ $bad -eq 0 ]
}

self_test() {
  local t; t="$(mktemp -d)"
  printf '%s\n' "Device        Boot    Start      End  Sectors  Size Id Type" \
    "/x/rpi5.img1  *           4  1638403  1638400  800M  c W95 FAT32 (LBA)" \
    "/x/rpi5.img2        1638404 22609923 20971520   10G b2 unknown" > "$t/fdisk"
  [ "$(parse_parts < "$t/fdisk" | tr '\n' ';')" = "4 1638400 c;1638404 20971520 b2;" ] || fail "self-test: parse_parts"
  printf '%s\n' "${EXPECT[@]}" > "$t/inv"
  expect_check "$t/inv" > /dev/null || fail "self-test: expect on a complete inventory"
  sed '1d' "$t/inv" > "$t/inv2"
  if expect_check "$t/inv2" > /dev/null; then fail "self-test: a missing fact was not caught"; fi
  echo "self-test: OK"
}

case "${1:-}" in
  --self-test) self_test; exit 0 ;;
  --expect) [ $# -eq 2 ] || fail "--expect OUTDIR"; expect_check "$2/inventory.txt"; exit $? ;;
  ""|-h|--help) sed -n '2,17p' "$0"; exit 2 ;;
esac
[ $# -ge 2 ] || fail "IMAGE OUTDIR"
IMG="$(realpath "$1")"; OUTD="$(realpath -m "$2")"; HASH=1
[ "${3:-}" = "--no-hash" ] && HASH=0
[ -f "$IMG" ] || fail "no image $IMG"
[ -x "$QH/usr/bin/dumpifs" ] || fail "no dumpifs in $SDP_DIR"
mkdir -p "$OUTD/mnt/p1" "$OUTD/mnt/p2" "$OUTD/ifs"
INV="$OUTD/inventory.txt"
: > "$INV"
say() { echo "$*" >> "$INV"; }
mounted=()
cleanup() { for m in "${mounted[@]}"; do sudo -n umount "$m" 2>/dev/null || true; done; }
trap cleanup EXIT

say "# inventory_rpi5.sh $(date -u +%Y-%m-%dT%H:%M:%SZ)"
say "image: $(basename "$IMG") $(stat -c %s "$IMG") bytes"
[ $HASH -eq 1 ] && say "image sha256: $(sha256sum "$IMG" | cut -d' ' -f1)"
say "## partitions (fdisk -l)"
fdisk -l "$IMG" | sed "s|$IMG|IMG|g" >> "$INV"
mapfile -t parts < <(fdisk -l "$IMG" | parse_parts)
[ ${#parts[@]} -ge 2 ] || fail "expected a FAT and a QNX6 partition"
read -r s1 n1 _ <<< "${parts[0]}"
read -r s2 n2 _ <<< "${parts[1]}"
opts=ro,loop,noexec,nosuid,nodev
sudo -n mount -o "$opts,offset=$((s1 * 512)),sizelimit=$((n1 * 512))" -t vfat "$IMG" "$OUTD/mnt/p1" && mounted+=("$OUTD/mnt/p1")
sudo -n modprobe qnx6 2>/dev/null || true
sudo -n mount -o "$opts,offset=$((s2 * 512)),sizelimit=$((n2 * 512))" -t qnx6 "$IMG" "$OUTD/mnt/p2" && mounted+=("$OUTD/mnt/p2")
P1="$OUTD/mnt/p1" P2="$OUTD/mnt/p2"

say "## boot partition (FAT)"
(cd "$P1" && ls -1 | grep -v '^overlays$' | while read -r f; do echo "boot: $f $(sha256sum "$f" | cut -d' ' -f1)"; done) >> "$INV"
grep -E '^(kernel|cmdline|enable_uart|arm_64bit|kernel_address)=' "$P1/config.txt" | sed 's/^/config.txt: /' >> "$INV"

say "## boot IFS (dumpifs qnx_sdp.ifs)"
qnxtool dumpifs "$P1/qnx_sdp.ifs" | awk '$NF ~ /^proc\/boot\// && $0 !~ /->/ {print "ifs: " $NF}' >> "$INV"
qnxtool dumpifs -x -d "$OUTD/ifs" "$P1/qnx_sdp.ifs" > /dev/null 2>&1 || true
IB="$OUTD/ifs/proc/boot"
say "## drivers the IFS starts (slm.cfg command + args)"
awk '/<SLM:command/ {gsub(/.*<SLM:command[^>]*>|<\/SLM:command>.*/, ""); c=$0}
     /<SLM:args>/ {gsub(/.*<SLM:args>|<\/SLM:args>.*/, ""); print "slm: " c " " $0; c=""}' "$IB/slm.cfg" |
  grep -E 'devc|devb|pci-server|msix|gpio|io-sock' >> "$INV"
say "## /system/etc/startup/post_startup.sh: RP1, USB, I2C, SPI, camera lines"
grep -nE 'msix-rp1|gpio-rp1|i2c-dwc|spi-dwc|usb_start|usblauncher|sensor -U|io-usb|devc-|UART' "$P2/etc/startup/post_startup.sh" |
  sed 's/^/post_startup.sh:/' >> "$INV"
grep -nE 'io-usb-otg|msix-rp1' "$P2/etc/usb_start.sh" | sed 's/^/usb_start.sh:/' >> "$INV"
grep -E '^(base|irq|input_clock|name)=' "$P2/etc/spi.conf" | sed 's/^/spi.conf: /' >> "$INV"
grep -nE 'devc-serusb' "$P2/etc/usblauncher/rules.lua" | sed 's/^/rules.lua:/' >> "$INV"

say "## system partition: drivers and libraries"
for f in bin/gpio-rp1 bin/msix-rp1 bin/i2c-dwc-rpi5 bin/spi-dwc bin/sensor bin/drm-rpi5 sbin/io-usb-otg sbin/fan-rpi5 \
         lib/dll/devu-hcd-dwc3-xhci.so lib/dll/devs-cgem.so lib/libcamapi.so.1 lib/libsensor.so.1 \
         lib/libimx708_external_camera.so.1 lib/libsensor_platform_broadcom_rpi5.so.1; do
  [ -e "$P2/$f" ] && say "system: $f"
done
for f in libimx708_external_camera.so.1 libsensor_platform_broadcom_rpi5.so.1 libcamapi.so.1 libsensor.so.1; do
  tag="$(strings -n 6 "$P2/lib/$f" | grep -m1 '^PACKAGE=' || true)"
  [ -n "$tag" ] && say "package: lib/$f $tag"
done
tag="$(strings -n 6 "$P2/bin/sensor" | grep -m1 '^PACKAGE=' || true)"; [ -n "$tag" ] && say "package: bin/sensor $tag"
tag="$(strings -n 6 "$IB/devc-serpl011-rpi5" | grep -m1 '^TAGID=' || true)"; [ -n "$tag" ] && say "package: proc/boot/devc-serpl011-rpi5 $tag"
strings -n 6 "$IB/devc-serpl011-rpi5" | grep -q 'Failed to map RP1 PCIe' && say "strings: proc/boot/devc-serpl011-rpi5 'Failed to map RP1 PCIe'"
find "$P2" "$IB" -name 'devc-serusb*' 2>/dev/null | grep -q . || say "absent: devc-serusb"
[ -e "$P2/include/camera/camera_api.h" ] || say "absent: include/camera/camera_api.h"
grep -E 'begin SENSOR_UNIT|type =|address =|i2c_path|use_hardware_capture|default_video_(format|resolution|framerate)|algorithm_config' \
  "$P2/etc/config/sensor/sensor_rpi5.conf" | grep -v '#' | sed 's/^ */sensor_rpi5.conf: /' >> "$INV"

say "## usage text (use) of the RP1 tools"
for f in "$IB/devc-serpl011-rpi5" "$IB/msix-rp1" "$IB/gpio-rp1" "$P2/bin/i2c-dwc-rpi5" "$P2/bin/spi-dwc"; do
  qnxtool use "$f" 2>/dev/null | head -3 | sed "s|^|use $(basename "$f"): |" >> "$INV" || true
done

say "## Pi 5 device tree in the image (bcm2712-rpi-5-b.dtb, read with tools/fdt_query.py)"
python3 -I "$HERE/fdt_query.py" "$P1/bcm2712-rpi-5-b.dtb" '^/axi/pcie@1000120000(/rp1)?$|rp1/serial@|rp1/spi@50000$|rp1/i2c@74000$' |
  awk '/^\// {n=$0; next} /^    (reg|interrupts|ranges|compatible) = / {sub(/^    /, ""); print "dtb: " n " " $0}' >> "$INV"

say "## installed SDP: aarch64le drivers and libraries"
(cd "$QT" && ls aarch64le/sbin | grep -E '^(devc-|devb-|io-|pci-server|spi|i2c)' | grep -v '\.sym$' | sed 's|^|sdp: aarch64le/sbin/|') >> "$INV"
(cd "$QT" && ls aarch64le/usr/lib | grep -E '^libcapture' | grep -v '\.sym$' | sed 's|^|sdp: aarch64le/usr/lib/|') >> "$INV"
(cd "$QT" && ls aarch64le/lib | grep -E '^lib(io-spi|i2c-master)' | sed 's|^|sdp: aarch64le/lib/|') >> "$INV"
find "$QT" "$SDP_DIR/host" -name 'startup-qemu-virt*' 2>/dev/null | grep -q . || say "sdp-absent: startup-qemu-virt"
[ -e "$QT/x86_64/sbin/devc-serpl011" ] || say "sdp-absent: x86_64/sbin/devc-serpl011"
ls "$SDP_DIR/.packages/metadata" | grep -E 'quickstart|bsp|capture|sf\.' | sed 's/^/sdp package: /' >> "$INV"
say "## sha256 of the drivers named above"
(cd "$IB" && sha256sum devc-serpl011-rpi5 gpio-rp1 msix-rp1 slm.cfg | sed 's/^/sha256 ifs: /') >> "$INV"
(cd "$P2" && sha256sum bin/i2c-dwc-rpi5 bin/spi-dwc bin/sensor etc/startup/post_startup.sh etc/spi.conf etc/config/sensor/sensor_rpi5.conf \
  etc/config/sensor/rpi5/rpi5_algorithm_imx708.json lib/libimx708_external_camera.so.1 lib/libsensor_platform_broadcom_rpi5.so.1 \
  lib/libcamapi.so.1 | sed 's/^/sha256 system: /') >> "$INV"
(cd "$QT" && sha256sum aarch64le/sbin/devc-serpl011 aarch64le/sbin/devc-serusb | sed 's/^/sha256 sdp: /') >> "$INV"
sed -i 's/[[:space:]]*$//' "$INV" # the tools' own trailing blanks (use, slm.cfg), not data
echo "wrote $INV ($(wc -l < "$INV") lines)"
expect_check "$INV" | tail -1
