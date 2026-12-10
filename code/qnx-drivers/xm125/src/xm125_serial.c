/* SPDX-License-Identifier: Apache-2.0 */
#include "xm125_serial.h"

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <termios.h>
#include <unistd.h>

long xm125_fd_read(int fd, void *buf, size_t n, int timeout_ms)
{
    struct pollfd p = { fd, POLLIN, 0 };
    for (;;) {
        int r = poll(&p, 1, timeout_ms);
        if (r < 0 && errno == EINTR)
            continue;
        if (r < 0)
            return -1;
        if (r == 0)
            return 0;
        ssize_t k = read(fd, buf, n);
        if (k < 0 && (errno == EINTR || errno == EAGAIN))
            continue;
        if (k == 0)
            return -1; /* end of file: the far end went away */
        return (long)k;
    }
}

int xm125_fd_write_all(int fd, const void *buf, size_t n)
{
    const uint8_t *p = buf;
    while (n > 0) {
        ssize_t k = write(fd, p, n);
        if (k < 0 && (errno == EINTR || errno == EAGAIN)) {
            struct pollfd q = { fd, POLLOUT, 0 };
            poll(&q, 1, 100);
            continue;
        }
        if (k <= 0)
            return -1;
        p += k;
        n -= (size_t)k;
    }
    return 0;
}

#if !defined(__QNX__)
/* Linux: speeds are symbolic constants. */
static speed_t linux_speed(uint32_t baud)
{
    switch (baud) {
    case 9600: return B9600;
    case 19200: return B19200;
    case 38400: return B38400;
    case 57600: return B57600;
    case 115200: return B115200;
    case 230400: return B230400;
    case 460800: return B460800;
    case 921600: return B921600;
#ifdef B1000000
    case 1000000: return B1000000;
#endif
#ifdef B2000000
    case 2000000: return B2000000;
#endif
#ifdef B3000000
    case 3000000: return B3000000;
#endif
    default: return 0;
    }
}
#endif

int xm125_tty_configure(int fd, uint32_t baud, bool rtscts)
{
    struct termios t;
    if (tcgetattr(fd, &t) < 0)
        return -1;
    t.c_iflag &= ~(tcflag_t)(IGNBRK | BRKINT | PARMRK | ISTRIP | INLCR | IGNCR | ICRNL | IXON | IXOFF);
    t.c_oflag &= ~(tcflag_t)OPOST;
    t.c_lflag &= ~(tcflag_t)(ECHO | ECHONL | ICANON | ISIG | IEXTEN);
    t.c_cflag &= ~(tcflag_t)(CSIZE | PARENB | CSTOPB);
    t.c_cflag |= CS8 | CREAD | CLOCAL;
#if defined(__QNX__)
    t.c_cflag &= ~(tcflag_t)(IHFLOW | OHFLOW);
    if (rtscts)
        t.c_cflag |= IHFLOW | OHFLOW;
    speed_t sp = (speed_t)baud; /* QNX speeds are the rate itself */
#else
    t.c_cflag &= ~(tcflag_t)CRTSCTS;
    if (rtscts)
        t.c_cflag |= CRTSCTS;
    speed_t sp = linux_speed(baud);
    if (sp == 0) {
        errno = EINVAL;
        return -1;
    }
#endif
    t.c_cc[VMIN] = 1;
    t.c_cc[VTIME] = 0;
    if (cfsetispeed(&t, sp) < 0 || cfsetospeed(&t, sp) < 0)
        return -1;
    return tcsetattr(fd, TCSADRAIN, &t);
}

int xm125_serial_open(struct xm125_serial *s, const char *path, uint32_t baud, bool rtscts, char *err, size_t cap)
{
    s->fd = open(path, O_RDWR | O_NOCTTY);
    if (s->fd < 0) {
        snprintf(err, cap, "open %s: %s", path, strerror(errno));
        return XM125_EIO;
    }
    if (xm125_tty_configure(s->fd, baud, rtscts) < 0) {
        snprintf(err, cap, "configure %s at %u baud: %s", path, (unsigned)baud, strerror(errno));
        close(s->fd);
        s->fd = -1;
        return XM125_EIO;
    }
    s->baud = baud;
    s->rtscts = rtscts;
    tcflush(s->fd, TCIOFLUSH);
    return XM125_OK;
}

int xm125_serial_set_baud(struct xm125_serial *s, uint32_t baud)
{
    /* Let the acknowledgement's last bytes leave at the old rate first. */
    tcdrain(s->fd);
    if (xm125_tty_configure(s->fd, baud, s->rtscts) < 0)
        return -1;
    s->baud = baud;
    return 0;
}

static long io_read(void *ctx, void *buf, size_t n, int timeout_ms)
{
    return xm125_fd_read(((struct xm125_serial *)ctx)->fd, buf, n, timeout_ms);
}

static int io_write(void *ctx, const void *buf, size_t n)
{
    return xm125_fd_write_all(((struct xm125_serial *)ctx)->fd, buf, n);
}

static int io_set_baud(void *ctx, uint32_t baud) { return xm125_serial_set_baud(ctx, baud); }

static int io_break(void *ctx) { return tcsendbreak(((struct xm125_serial *)ctx)->fd, 0); }

static int io_flush(void *ctx) { return tcflush(((struct xm125_serial *)ctx)->fd, TCIFLUSH); }

void xm125_serial_bind(struct xm125_serial *s, struct xm125_io *io, bool with_break)
{
    memset(io, 0, sizeof *io);
    io->ctx = s;
    io->read = io_read;
    io->write = io_write;
    io->set_baud = io_set_baud;
    io->send_break = with_break ? io_break : NULL;
    io->flush_input = io_flush;
}

void xm125_serial_close(struct xm125_serial *s)
{
    if (s->fd >= 0)
        close(s->fd);
    s->fd = -1;
}
