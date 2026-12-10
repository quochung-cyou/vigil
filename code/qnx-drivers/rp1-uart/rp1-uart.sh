#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Bring up an RP1 UART on a Raspberry Pi 5 running the QNX SDP 8.0 quick-start
# image, with the drivers that image already ships: gpio-rp1 (pin function),
# msix-rp1 (the RP1 interrupt's MSI-X vector) and devc-serpl011-rpi5 (QNX's
# PL011 driver built for the Pi 5). Nothing here is a new driver.
#
#   rp1-uart.sh show UART [options]     print the commands, run nothing
#   rp1-uart.sh up UART [options]       run them, then wait for /dev/serN
#   rp1-uart.sh --self-test             check the generated commands (runs on any POSIX sh)
#
#   UART      uart0 | uart2 | uart3 | uart4   (uart1 is on GPIO0/1, the HAT ID EEPROM pins:
#             refused unless --allow-id-pins; uart5 is not on the 40-pin header)
#   --baud B  initial rate (default 115200)
#   --flow    RTS/CTS on the UART's CTS/RTS pins (default: off)
#   --unit N  /dev/serN (default: 2 for uart0, 3 for uart2, 4 for uart3, 5 for uart4)
#   --ibuf N  the driver's raw input buffer in bytes (devc -I; driver default 2048). A radar
#             frame of the ceiling session is about 2.7 kB: 16384 holds several, so a reader
#             that is late by a few frames costs no flow-control stop
#   --clock HZ  clk_uart (default 48000000: RP1 datasheet 2.5.5 "typically 48MHz"; the RP1
#             clock registers are not documented, so this is the firmware's setting, unverified)
#
# Where each number comes from (docs/qnx/DRIVERS.md has the commands and outputs):
#   base      0x1f_0000_0000 + (RP1 address - 0x4000_0000): the RP1 peripheral window as the
#             image itself uses it (spi.conf base=0x1f00050000 for spi0 at 0x40050000;
#             i2c-dwc-rpi5 -p0x1f00074000 for i2c1 at 0x40074000) and as the Pi 5 device tree
#             maps it (pcie ranges PCI 0 -> CPU 0x1f00000000; rp1 ranges 0xc040000000 -> PCI 0).
#             UART addresses: RP1 datasheet Table 22.
#   rp1 irq   uart0 25, uart1 42, uart2 43, uart3 44, uart4 45: the Pi 5 device tree in the
#             image (serial@30000 interrupts <0x19 0x4> ...); the image's own post_startup.sh
#             enables 43,45 for "UART2/UART4"; msix-rp1 prints the name when it configures one.
#   vector    160 + rp1 irq: the offset every RP1 interrupt in the image uses
#             (SPI0 19 -> 179, I2C1 8 -> 0xa8, I2C4 11 -> 0xab, I2C6 13 -> 0xad,
#             USB2 31 -> 0xbf, USB3 36 -> 0xc4).
#   pins      RP1 datasheet Table 4 (function select): uart0 a4 on GPIO14-17; uartN a2 on
#             GPIO 4(N-1)..4(N-1)+3 for N=1..4; TX, RX, CTS, RTS in that order. Pulls as the
#             device tree's rp1_uart0 pin groups: TX none, RX up, CTS up, RTS none.
set -eu

fail() { echo "rp1-uart: $*" >&2; exit 1; }

# uart: rp1_irq rp1_addr base alt tx rx cts rts default_unit
# (base = 0x1f00000000 + rp1_addr - 0x40000000, written out because the image's ksh may
# have no printf; --self-test recomputes it on the host)
table() {
  case "$1" in
    uart0) echo "25 0x40030000 0x1f00030000 a4 14 15 16 17 2" ;;
    uart1) echo "42 0x40034000 0x1f00034000 a2 0 1 2 3 6" ;;
    uart2) echo "43 0x40038000 0x1f00038000 a2 4 5 6 7 3" ;;
    uart3) echo "44 0x4003c000 0x1f0003c000 a2 8 9 10 11 4" ;;
    uart4) echo "45 0x40040000 0x1f00040000 a2 12 13 14 15 5" ;;
    *) return 1 ;;
  esac
}

commands() { # uart baud flow unit clock [ibuf]
  uart=$1 baud=$2 flow=$3 unit=$4 clock=$5 ibuf=${6:-}
  row=$(table "$uart") || fail "unknown UART $uart (uart0..uart4)"
  set -- $row
  irq=$1 base=$3 alt=$4 tx=$5 rx=$6 cts=$7 rts=$8
  [ -n "$unit" ] || unit=$9
  vector=$((160 + irq))
  echo "gpio-rp1 set $tx $alt pn"
  echo "gpio-rp1 set $rx $alt pu"
  if [ "$flow" = 1 ]; then
    echo "gpio-rp1 set $cts $alt pu"
    echo "gpio-rp1 set $rts $alt pn"
    fl=-f
  else
    fl=-F
  fi
  echo "msix-rp1 --mode=config $irq"
  ib=""
  [ -z "$ibuf" ] || ib=" -I$ibuf"
  echo "devc-serpl011-rpi5 -E -b$baud -c$clock$ib $fl -u$unit $base,$vector"
  echo "waitfor /dev/ser$unit 5"
}

self_test() {
  for u in uart0 uart1 uart2 uart3 uart4; do
    set -- $(table $u)
    [ "$(printf '0x%x' $(($2 + 0x1f00000000 - 0x40000000)))" = "$3" ] || fail "self-test: $u base $3 is not 0x1f00000000 + $2 - 0x40000000"
  done
  got=$(commands uart0 921600 1 "" 48000000)
  want='gpio-rp1 set 14 a4 pn
gpio-rp1 set 15 a4 pu
gpio-rp1 set 16 a4 pu
gpio-rp1 set 17 a4 pn
msix-rp1 --mode=config 25
devc-serpl011-rpi5 -E -b921600 -c48000000 -f -u2 0x1f00030000,185
waitfor /dev/ser2 5'
  [ "$got" = "$want" ] || { printf 'uart0 got:\n%s\nwant:\n%s\n' "$got" "$want"; fail "self-test uart0"; }
  got=$(commands uart2 115200 0 "" 48000000)
  want='gpio-rp1 set 4 a2 pn
gpio-rp1 set 5 a2 pu
msix-rp1 --mode=config 43
devc-serpl011-rpi5 -E -b115200 -c48000000 -F -u3 0x1f00038000,203
waitfor /dev/ser3 5'
  [ "$got" = "$want" ] || { printf 'uart2 got:\n%s\nwant:\n%s\n' "$got" "$want"; fail "self-test uart2"; }
  got=$(commands uart4 460800 1 7 48000000 | sed -n 6p)
  [ "$got" = "devc-serpl011-rpi5 -E -b460800 -c48000000 -f -u7 0x1f00040000,205" ] || fail "self-test uart4: $got"
  got=$(commands uart3 115200 0 "" 50000000 | sed -n 4p)
  [ "$got" = "devc-serpl011-rpi5 -E -b115200 -c50000000 -F -u4 0x1f0003c000,204" ] || fail "self-test uart3: $got"
  got=$(commands uart0 115200 1 "" 48000000 16384 | sed -n 6p)
  [ "$got" = "devc-serpl011-rpi5 -E -b115200 -c48000000 -I16384 -f -u2 0x1f00030000,185" ] || fail "self-test --ibuf: $got"
  if (commands uart5 115200 0 "" 48000000) >/dev/null 2>&1; then fail "self-test: uart5 accepted"; fi
  echo "rp1-uart self-test: OK"
}

[ $# -ge 1 ] || { sed -n '3,20p' "$0"; exit 2; }
case "$1" in
  --self-test) self_test; exit 0 ;;
  show|up) mode=$1 ;;
  *) sed -n '3,20p' "$0"; exit 2 ;;
esac
shift
[ $# -ge 1 ] || fail "which UART?"
uart=$1; shift
baud=115200 flow=0 unit="" clock=48000000 allow_id=0 ibuf=""
while [ $# -gt 0 ]; do
  case "$1" in
    --baud) baud=$2; shift ;;
    --flow) flow=1 ;;
    --unit) unit=$2; shift ;;
    --clock) clock=$2; shift ;;
    --ibuf) ibuf=$2; shift ;;
    --allow-id-pins) allow_id=1 ;;
    *) fail "unknown option $1" ;;
  esac
  shift
done
[ "$uart" != uart1 ] || [ "$allow_id" = 1 ] || fail "uart1 uses GPIO0/1, the HAT ID EEPROM pins (--allow-id-pins to use it anyway)"
cmds=$(commands "$uart" "$baud" "$flow" "$unit" "$clock" "$ibuf")
if [ "$mode" = show ]; then
  echo "$cmds"
  exit 0
fi
echo "$cmds" | while IFS= read -r line; do
  echo "+ $line"
  case "$line" in
    devc-serpl011-rpi5*) $line & ;;
    *) $line ;;
  esac
done
