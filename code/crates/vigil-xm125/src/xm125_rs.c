/* SPDX-License-Identifier: Apache-2.0
 * A scalar-only C surface over libxm125 (code/qnx-drivers/xm125) for the Rust side:
 * an opaque handle and plain arguments, so Rust never mirrors a C struct layout. */
#include "xm125.h"
#include "xm125_serial.h"
#include "../../../qnx-drivers/xm125/emu/xm125_emu.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

struct xm125_rs {
    struct xm125_serial ser;
    struct xm125_client c;
    struct xm125_sensor_config cfg;
    int own_fd;
};

static long fd_read(void *ctx, void *b, size_t n, int t) { return xm125_fd_read(((struct xm125_rs *)ctx)->ser.fd, b, n, t); }
static int fd_write(void *ctx, const void *b, size_t n) { return xm125_fd_write_all(((struct xm125_rs *)ctx)->ser.fd, b, n); }
static int fd_baud(void *ctx, uint32_t b)
{
    (void)ctx;
    (void)b; /* a socket has no line speed */
    return 0;
}

static struct xm125_rs *finish_open(struct xm125_rs *h, const struct xm125_io *io, uint32_t want_baud, int timeout_ms, char *err,
                                    size_t cap)
{
    int r = xm125_open(&h->c, io, want_baud, timeout_ms);
    if (r != XM125_OK) {
        snprintf(err, cap, "%s", xm125_error(&h->c));
        xm125_close(&h->c);
        if (h->own_fd)
            xm125_serial_close(&h->ser);
        free(h);
        return NULL;
    }
    return h;
}

struct xm125_rs *xm125_rs_open_serial(const char *dev, uint32_t boot_baud, uint32_t want_baud, int rtscts, int brk, int timeout_ms,
                                      char *err, size_t cap)
{
    struct xm125_rs *h = calloc(1, sizeof *h);
    if (!h)
        return NULL;
    if (xm125_serial_open(&h->ser, dev, boot_baud, rtscts != 0, err, cap) != XM125_OK) {
        free(h);
        return NULL;
    }
    h->own_fd = 1;
    struct xm125_io io;
    xm125_serial_bind(&h->ser, &io, brk != 0);
    return finish_open(h, &io, want_baud, timeout_ms, err, cap);
}

/* An already-connected stream (e.g. one end of a socket pair in tests); fd stays the caller's. */
struct xm125_rs *xm125_rs_open_fd(int fd, uint32_t want_baud, int timeout_ms, char *err, size_t cap)
{
    struct xm125_rs *h = calloc(1, sizeof *h);
    if (!h)
        return NULL;
    h->ser.fd = fd;
    struct xm125_io io = { h, fd_read, fd_write, fd_baud, NULL, NULL };
    return finish_open(h, &io, want_baud, timeout_ms, err, cap);
}

int xm125_rs_setup(struct xm125_rs *h, int32_t start_point, uint16_t num_points, uint16_t step_length, uint8_t profile,
                   uint16_t hwaas, uint8_t receiver_gain, uint8_t prf, uint16_t sweeps_per_frame, double sweep_rate_hz,
                   double frame_rate_hz, int timeout_ms)
{
    xm125_sensor_config_default(&h->cfg);
    struct xm125_subsweep *s = &h->cfg.subsweeps[0];
    s->start_point = start_point;
    s->num_points = num_points;
    s->step_length = step_length;
    s->profile = profile;
    s->hwaas = hwaas;
    s->receiver_gain = receiver_gain;
    s->prf = (enum xm125_prf)prf;
    h->cfg.sweeps_per_frame = sweeps_per_frame;
    h->cfg.sweep_rate_hz = sweep_rate_hz;
    h->cfg.frame_rate_hz = frame_rate_hz;
    return xm125_setup(&h->c, 1, &h->cfg, -1, timeout_ms);
}

int xm125_rs_start(struct xm125_rs *h, int timeout_ms) { return xm125_start(&h->c, timeout_ms); }

/* One frame into iq (cap_pairs pairs of int16). flags: bit0 data_saturated, bit1 frame_delayed,
 * bit2 calibration_needed. */
int xm125_rs_next(struct xm125_rs *h, int16_t *iq, uint32_t cap_pairs, uint32_t *n_pairs, uint32_t *sweeps, uint32_t *points,
                  double *time_s, uint64_t *seq, uint8_t *flags, int timeout_ms)
{
    struct xm125_frame f;
    int r = xm125_next(&h->c, &f, timeout_ms);
    if (r != XM125_OK)
        return r;
    if (f.num_complex > cap_pairs)
        return XM125_ESPACE;
    memcpy(iq, f.iq, (size_t)f.num_complex * 4);
    *n_pairs = f.num_complex;
    *sweeps = f.sweeps;
    *points = f.points;
    *time_s = f.time_s;
    *seq = f.seq;
    *flags = (uint8_t)(f.info.data_saturated | (f.info.frame_delayed << 1) | (f.info.calibration_needed << 2));
    return XM125_OK;
}

int xm125_rs_stop(struct xm125_rs *h, int timeout_ms) { return xm125_stop(&h->c, timeout_ms); }
const char *xm125_rs_error(const struct xm125_rs *h) { return xm125_error(&h->c); }
uint32_t xm125_rs_baud(const struct xm125_rs *h) { return h->c.baud; }
const char *xm125_rs_rss_version(const struct xm125_rs *h) { return h->c.sys.rss_version; }
uint32_t xm125_rs_crc32(const struct xm125_rs *h) { return h->c.stats.crc32; }

void xm125_rs_close(struct xm125_rs *h)
{
    if (!h)
        return;
    if (h->c.streaming)
        xm125_stop(&h->c, 1000);
    xm125_close(&h->c);
    if (h->own_fd)
        xm125_serial_close(&h->ser);
    free(h);
}

/* Test fixture: serve the emulator (default options) on fd until stop_streaming, sending
 * exactly max_frames frames per streaming session and then waiting for the stop. */
int xm125_rs_emu_serve(int fd, uint64_t max_frames, uint64_t *frames, uint32_t *crc)
{
    struct xm125_emu_opts o;
    xm125_emu_defaults(&o);
    o.max_frames = max_frames;
    struct xm125_emu_stats st;
    int r = xm125_emu_serve(fd, &o, &st, NULL, NULL);
    *frames = st.frames;
    *crc = st.crc32;
    return r;
}
