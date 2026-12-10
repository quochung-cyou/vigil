/* SPDX-License-Identifier: Apache-2.0
 * POSIX termios transport for libxm125: a QNX io-char device (/dev/serN from
 * devc-serpl011, devc-ser8250, devc-serusb) or a Linux tty/pty. */
#ifndef XM125_SERIAL_H
#define XM125_SERIAL_H

#include "xm125.h"

#ifdef __cplusplus
extern "C" {
#endif

struct xm125_serial {
    int fd;
    uint32_t baud;
    bool rtscts;
};

/* Open raw 8N1 at baud; rtscts enables hardware flow control (QNX IHFLOW|OHFLOW,
 * Linux CRTSCTS). Returns XM125_OK or a negative code with err filled. */
int xm125_serial_open(struct xm125_serial *s, const char *path, uint32_t baud, bool rtscts, char *err, size_t cap);
int xm125_serial_set_baud(struct xm125_serial *s, uint32_t baud);
/* Fill io with this transport. with_break: send a break, as the Exploration Tool does on connect. */
void xm125_serial_bind(struct xm125_serial *s, struct xm125_io *io, bool with_break);
void xm125_serial_close(struct xm125_serial *s);

/* Generic fd helpers (also used by the emulator): poll + read with a timeout, write all. */
long xm125_fd_read(int fd, void *buf, size_t n, int timeout_ms);
int xm125_fd_write_all(int fd, const void *buf, size_t n);
/* Apply raw 8N1 + speed + flow control to an open tty fd. */
int xm125_tty_configure(int fd, uint32_t baud, bool rtscts);

#ifdef __cplusplus
}
#endif
#endif
