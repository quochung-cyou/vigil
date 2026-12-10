# SPDX-License-Identifier: Apache-2.0
# Started (detached) by /boot/onboot on the Pi 5's QNX quick-start image.
# 1. waits for /data and for the image's own msix-rp1 server and USB stack;
# 2. copies the binaries from the FAT partition to /data/var/qnxdrv/bin;
# 3. brings up the UARTs listed in /boot/qnxdrv/uarts.conf with rp1-uart.sh
#    (QNX's devc-serpl011-rpi5, gpio-rp1, msix-rp1: nothing new);
# 4. starts devc-serusb (from the SDP) for USB serial adapters, if present;
# 5. writes everything it did to /boot/qnxdrv/log.txt, readable on any PC.
LOG=/boot/qnxdrv/log.txt
BIN=/data/var/qnxdrv/bin
exec > $LOG 2>&1
echo "qnxdrv start $(date)"

waitfor /data/var 120 || { echo "no /data/var"; exit 1; }
mkdir -p $BIN
for f in /boot/qnxdrv/bin/*; do
  [ -f "$f" ] || continue
  cp -f "$f" $BIN/ && chmod 755 $BIN/$(basename $f)
done
cp -f /boot/qnxdrv/rp1-uart.sh $BIN/rp1-uart.sh && chmod 755 $BIN/rp1-uart.sh
ls -l $BIN

# msix-rp1 in status mode fails until the server (started by the image) runs.
n=0
until msix-rp1 25 > /dev/null 2>&1; do
  n=$((n + 1))
  [ $n -lt 180 ] || { echo "msix-rp1 server not running after 180 s"; exit 1; }
  sleep 1
done
echo "msix-rp1 server up after ${n} s"

# One UART per line: uartN [rp1-uart.sh options], e.g. "uart0 --baud 115200 --flow".
if [ -f /boot/qnxdrv/uarts.conf ]; then
  grep -v '^#' /boot/qnxdrv/uarts.conf | while read -r uart opts; do
    [ -n "$uart" ] || continue
    echo "== $uart $opts"
    ksh $BIN/rp1-uart.sh up $uart $opts
  done
fi
msix-rp1 25,42,43,44,45
ls -l /dev/ser*

if [ -x $BIN/devc-serusb ]; then
  if waitfor /dev/usb/io-usb-otg 60; then
    echo "== devc-serusb (insertion mode: attaches to supported adapters as they appear)"
    $BIN/devc-serusb -d path=/dev/usb/io-usb-otg &
  else
    echo "no /dev/usb/io-usb-otg: devc-serusb not started"
  fi
fi
sleep 3
ls -l /dev/ser* /dev/serusb* 2>/dev/null
echo "qnxdrv done $(date)"
