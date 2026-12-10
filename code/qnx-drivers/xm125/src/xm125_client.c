/* SPDX-License-Identifier: Apache-2.0
 * The client session, following exploration_client.py and message_stream.py:
 * a header line ending in '\n', then exactly payload_size bytes when the header
 * has payload_size; while waiting for one message kind, log messages are kept,
 * an error message fails the call, other kinds are passed over. */
#include "xm125.h"

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define RBUF_CAP (XM125_HEADER_MAX + 65536)

static int fail(struct xm125_client *c, int code, const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(c->err, sizeof c->err, fmt, ap);
    va_end(ap);
    return code;
}

const char *xm125_error(const struct xm125_client *c) { return c->err; }

static int64_t now_ms(void)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

static int remaining(int64_t deadline)
{
    if (deadline < 0)
        return -1;
    int64_t r = deadline - now_ms();
    return r < 0 ? 0 : (int)r;
}

static int fill(struct xm125_client *c, int64_t deadline)
{
    if (c->rpos > 0) {
        memmove(c->rbuf, c->rbuf + c->rpos, c->rlen - c->rpos);
        c->rlen -= c->rpos;
        c->rpos = 0;
    }
    if (c->rlen == c->rcap)
        return fail(c, XM125_EPROTO, "receive buffer full without a message boundary");
    for (;;) {
        int t = remaining(deadline);
        long n = c->io.read(c->io.ctx, c->rbuf + c->rlen, c->rcap - c->rlen, t);
        if (n > 0) {
            c->rlen += (size_t)n;
            return XM125_OK;
        }
        if (n < 0)
            return fail(c, XM125_EIO, "read failed");
        if (t == 0)
            return fail(c, XM125_ETIMEDOUT, "timed out waiting for the server");
    }
}

static int read_line(struct xm125_client *c, char **line, size_t *len, int64_t deadline)
{
    size_t scanned = 0;
    for (;;) {
        uint8_t *start = c->rbuf + c->rpos;
        size_t avail = c->rlen - c->rpos;
        uint8_t *nl = scanned < avail ? memchr(start + scanned, '\n', avail - scanned) : NULL;
        if (nl) {
            if ((size_t)(nl - start) + 1 > XM125_HEADER_MAX)
                return fail(c, XM125_EPROTO, "header longer than %d bytes", XM125_HEADER_MAX);
            *line = (char *)start;
            *len = (size_t)(nl - start) + 1;
            c->rpos += *len;
            c->stats.header_bytes += *len;
            return XM125_OK;
        }
        if (avail >= XM125_HEADER_MAX)
            return fail(c, XM125_EPROTO, "header longer than %d bytes", XM125_HEADER_MAX);
        scanned = avail;
        int r = fill(c, deadline);
        if (r)
            return r;
        /* fill() compacted the buffer: the scan restarts at the same message start */
    }
}

static int read_payload(struct xm125_client *c, size_t n, int64_t deadline)
{
    if (n > c->payload_cap) {
        uint8_t *p = realloc(c->payload, n);
        if (!p)
            return fail(c, XM125_ENOMEM, "payload of %zu bytes", n);
        c->payload = p;
        c->payload_cap = n;
    }
    size_t got = 0;
    while (got < n) {
        size_t avail = c->rlen - c->rpos;
        if (avail == 0) {
            int r = fill(c, deadline);
            if (r)
                return r;
            continue;
        }
        size_t take = avail < n - got ? avail : n - got;
        memcpy(c->payload + got, c->rbuf + c->rpos, take);
        c->rpos += take;
        got += take;
    }
    return XM125_OK;
}

/* One message: header (+ payload into c->payload). */
static int recv_msg(struct xm125_client *c, struct xm125_msg *m, int64_t deadline)
{
    char *line = NULL;
    size_t len = 0;
    int r = read_line(c, &line, &len, deadline);
    if (r)
        return r;
    /* The header is parsed in place; copy it out first: read_payload may move the buffer. */
    char hdr[XM125_HEADER_MAX];
    memcpy(hdr, line, len);
    if (xm125_parse_header(hdr, len, m) != XM125_OK) {
        size_t show = len > 120 ? 120 : len;
        return fail(c, XM125_EPROTO, "cannot decode header %.*s", (int)show, hdr);
    }
    if (m->has_payload_size && m->payload_size > 0)
        return read_payload(c, m->payload_size, deadline);
    return XM125_OK;
}

static int wait_for(struct xm125_client *c, enum xm125_msg_kind want, struct xm125_msg *m, int timeout_ms)
{
    int64_t deadline = timeout_ms < 0 ? -1 : now_ms() + timeout_ms;
    for (;;) {
        int r = recv_msg(c, m, deadline);
        if (r)
            return r;
        if (m->kind == want)
            return XM125_OK;
        switch (m->kind) {
        case XM125_MSG_LOG:
            c->stats.log_messages++;
            snprintf(c->last_log, sizeof c->last_log, "%s", m->text);
            if (strcmp(m->log_level, "ERROR") == 0)
                snprintf(c->last_error_log, sizeof c->last_error_log, "%s", m->text);
            break;
        case XM125_MSG_ERROR:
            return fail(c, XM125_ESERVER, "server error: %s%s%s%s", m->text, c->last_error_log[0] ? " (" : "",
                        c->last_error_log, c->last_error_log[0] ? ")" : "");
        case XM125_MSG_EMPTY_RESULT:
            return fail(c, XM125_EPROTO, "Received an empty Result from Server.");
        case XM125_MSG_UNKNOWN:
            return fail(c, XM125_EPROTO, "could not parse a response while waiting for %s", xm125_msg_kind_name(want));
        default:
            break; /* e.g. results still in flight while waiting for stop */
        }
    }
}

static int send_cmd(struct xm125_client *c, const char *cmd, int n)
{
    if (n < 0)
        return fail(c, n, "command does not fit");
    if (c->io.write(c->io.ctx, cmd, (size_t)n) < 0)
        return fail(c, XM125_EIO, "write failed");
    return XM125_OK;
}

static void sleep_ms(int ms)
{
    struct timespec ts = { ms / 1000, (long)(ms % 1000) * 1000000L };
    while (nanosleep(&ts, &ts) != 0) {
    }
}

int xm125_open(struct xm125_client *c, const struct xm125_io *io, uint32_t want_baud, int timeout_ms)
{
    memset(c, 0, sizeof *c);
    c->io = *io;
    c->baud = XM125_DEFAULT_BAUD;
    c->rcap = RBUF_CAP;
    c->rbuf = malloc(c->rcap);
    if (!c->rbuf)
        return fail(c, XM125_ENOMEM, "receive buffer");
    /* ExploreSerialLink.connect: send_break, sleep 1 s, flush input */
    if (c->io.send_break) {
        c->io.send_break(c->io.ctx);
        sleep_ms(1000);
        if (c->io.flush_input)
            c->io.flush_input(c->io.ctx);
    }
    char cmd[128];
    struct xm125_msg m;
    int r = send_cmd(c, cmd, xm125_cmd_get_system_info(cmd, sizeof cmd));
    if (r || (r = wait_for(c, XM125_MSG_SYSTEM_INFO, &m, timeout_ms)))
        return r;
    c->sys = m.system_info;
    if (strcmp(c->sys.sensor, "a121") != 0)
        return fail(c, XM125_ENOSYS, "Wrong sensor version, expected a121 but got %s", c->sys.sensor);
    r = send_cmd(c, cmd, xm125_cmd_get_sensor_info(cmd, sizeof cmd));
    if (r || (r = wait_for(c, XM125_MSG_SENSOR_INFO, &m, timeout_ms)))
        return r;
    c->num_sensors = m.num_sensors;
    c->connected_mask = m.connected_mask;
    if (c->connected_mask == 0)
        return fail(c, XM125_EIO, "Exploration server is running but no sensors are detected.");
    if (xm125_parse_version(c->sys.rss_version, &c->version) != XM125_OK)
        return fail(c, XM125_EPROTO, "not an RSS version: %s", c->sys.rss_version);
    c->proto = xm125_protocol_for(&c->version);
    if (c->proto == XM125_PROTO_TOO_OLD)
        return fail(c, XM125_ENOSYS, "RSS %s is older than a121-v0.7.0-37; update the Exploration Server", c->sys.rss_version);
    /* _update_baudrate: the server's max_baudrate, or an explicit rate within [115200, max] */
    uint32_t use = want_baud ? want_baud : (c->sys.max_baudrate ? c->sys.max_baudrate : XM125_DEFAULT_BAUD);
    if (use != XM125_DEFAULT_BAUD) {
        if (c->sys.max_baudrate == 0)
            return fail(c, XM125_ENOSYS, "server reports no max_baudrate; it stays at %d", XM125_DEFAULT_BAUD);
        if (use > c->sys.max_baudrate)
            return fail(c, XM125_EINVAL, "Cannot set a baudrate higher than %u", (unsigned)c->sys.max_baudrate);
        if (use < XM125_DEFAULT_BAUD)
            return fail(c, XM125_EINVAL, "Cannot set a baudrate lower than %d", XM125_DEFAULT_BAUD);
        r = send_cmd(c, cmd, xm125_cmd_set_uart_baudrate(cmd, sizeof cmd, use));
        if (r || (r = wait_for(c, XM125_MSG_SET_BAUDRATE, &m, timeout_ms)))
            return r;
        if (!c->io.set_baud || c->io.set_baud(c->io.ctx, use) < 0)
            return fail(c, XM125_EIO, "could not switch the local line to %u baud", (unsigned)use);
        c->baud = use;
    }
    return XM125_OK;
}

int xm125_setup(struct xm125_client *c, unsigned sensor_id, const struct xm125_sensor_config *cfg, double update_rate_hz,
                int timeout_ms)
{
    if (c->streaming)
        return fail(c, XM125_EINVAL, "Session is currently running, can't setup.");
    if (sensor_id < 1 || sensor_id > 32 || !(c->connected_mask & (1u << (sensor_id - 1))))
        return fail(c, XM125_EINVAL, "sensor %u is not connected", sensor_id);
    char why[160];
    if (xm125_sensor_config_validate(cfg, why, sizeof why) != XM125_OK)
        return fail(c, XM125_EINVAL, "%s", why);
    char cmd[2048];
    int n = xm125_cmd_setup(cmd, sizeof cmd, c->proto, sensor_id, cfg, update_rate_hz);
    if (n == XM125_ENOSYS)
        return fail(c, XM125_ENOSYS, "Connected Exploration server does not support IQ imbalance compensation.");
    struct xm125_msg m;
    int r = send_cmd(c, cmd, n);
    if (r || (r = wait_for(c, XM125_MSG_SETUP, &m, timeout_ms)))
        return r;
    uint32_t want_frame = xm125_frame_points(cfg), want_sweep = want_frame / cfg->sweeps_per_frame;
    if (m.metadata.frame_data_length != want_frame || m.metadata.sweep_data_length != want_sweep)
        return fail(c, XM125_EPROTO, "server metadata frame %u / sweep %u, configured %u / %u",
                    (unsigned)m.metadata.frame_data_length, (unsigned)m.metadata.sweep_data_length, (unsigned)want_frame,
                    (unsigned)want_sweep);
    c->md = m.metadata;
    c->set_up = true;
    c->have_min_tick = false;
    c->min_tick = 0;
    return XM125_OK;
}

int xm125_start(struct xm125_client *c, int timeout_ms)
{
    if (!c->set_up)
        return fail(c, XM125_EINVAL, "setup first");
    if (c->streaming)
        return fail(c, XM125_EINVAL, "Session is already started.");
    char cmd[64];
    struct xm125_msg m;
    int r = send_cmd(c, cmd, xm125_cmd_start_streaming(cmd, sizeof cmd));
    if (r || (r = wait_for(c, XM125_MSG_START, &m, timeout_ms)))
        return r;
    c->streaming = true;
    memset(&c->stats, 0, sizeof c->stats);
    return XM125_OK;
}

int xm125_next(struct xm125_client *c, struct xm125_frame *f, int timeout_ms)
{
    if (!c->streaming)
        return fail(c, XM125_EINVAL, "Session is not started.");
    struct xm125_msg m;
    int r = wait_for(c, XM125_MSG_RESULT, &m, timeout_ms);
    if (r)
        return r;
    size_t want = (size_t)c->md.frame_data_length * 4; /* 4 = sizeof(int_16_complex) */
    if (!m.has_payload_size || m.payload_size != want)
        return fail(c, XM125_EPROTO, "result payload %u bytes, metadata says %zu", (unsigned)m.payload_size, want);
#if defined(__BYTE_ORDER__) && __BYTE_ORDER__ == __ORDER_BIG_ENDIAN__
    for (size_t i = 0; i + 1 < want; i += 2) {
        uint8_t t = c->payload[i];
        c->payload[i] = c->payload[i + 1];
        c->payload[i + 1] = t;
    }
#endif
    uint64_t tick = m.result.tick;
    if (xm125_unwrap_ticks(&tick, 1, 1ULL << 32, &c->have_min_tick, &c->min_tick) != XM125_OK)
        return fail(c, XM125_EPROTO, "Tick value out of bounds");
    f->iq = (const int16_t *)(const void *)c->payload;
    f->num_complex = c->md.frame_data_length;
    f->points = c->md.sweep_data_length;
    f->sweeps = c->md.sweep_data_length ? c->md.frame_data_length / c->md.sweep_data_length : 0;
    f->tick_unwrapped = tick;
    f->time_s = (double)tick / c->sys.ticks_per_second;
    f->info = m.result;
    f->seq = c->stats.frames;
    c->stats.frames++;
    c->stats.payload_bytes += want;
    c->stats.crc32 = xm125_crc32(c->stats.crc32, c->payload, want);
    c->stats.delayed += m.result.frame_delayed;
    c->stats.saturated += m.result.data_saturated;
    c->stats.calibration_needed += m.result.calibration_needed;
    return XM125_OK;
}

int xm125_stop(struct xm125_client *c, int timeout_ms)
{
    if (!c->streaming)
        return fail(c, XM125_EINVAL, "Session is not started.");
    char cmd[64];
    struct xm125_msg m;
    int r = send_cmd(c, cmd, xm125_cmd_stop_streaming(cmd, sizeof cmd));
    if (r || (r = wait_for(c, XM125_MSG_STOP, &m, timeout_ms)))
        return r;
    c->streaming = false;
    return XM125_OK;
}

void xm125_close(struct xm125_client *c)
{
    free(c->rbuf);
    free(c->payload);
    c->rbuf = NULL;
    c->payload = NULL;
    c->rcap = c->rlen = c->rpos = c->payload_cap = 0;
}
