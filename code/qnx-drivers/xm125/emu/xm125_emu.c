/* SPDX-License-Identifier: Apache-2.0 */
#include "xm125_emu.h"

#include "../src/xm125_json.h"
#include "xm125.h"
#include "xm125_serial.h"

#include <errno.h>
#include <math.h>
#include <poll.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

void xm125_emu_defaults(struct xm125_emu_opts *o)
{
    memset(o, 0, sizeof *o);
    /* An RSS version string from Acconeer's own factory test that selects the latest protocol. */
    o->rss_version = "a121-v1.9.0-84-g605f449bc9";
    o->iq_imb_key = true;
    /* Acconeer FAQ (docs/exploration_tool/faq.rst): the Exploration Tool "defaults to auto-baud
     * at 2 Mbps" on the XM125, i.e. the server reports max_baudrate 2000000. */
    o->max_baudrate = 2000000;
    o->ticks_per_second = 1000000;
    o->tick0 = 4294000000u; /* wraps about 0.97 s into the stream */
    o->line_baud = 0;
    o->line_follows_baud = true;
    o->target_m = 1.0;
    o->breath_hz = 0.25;
    o->breath_amp_m = 0.004;
    o->amplitude = 2000;
    o->noise = 20;
    o->seed = 1;
    o->exit_on_stop = true;
    o->temperature = 25;
}

struct emu {
    int fd;
    const struct xm125_emu_opts *o;
    struct xm125_emu_stats *st;
    int (*set_baud)(int, uint32_t, void *);
    void *ud;
    struct xm125_sensor_config cfg;
    double update_rate;
    char *in; /* XM125_HEADER_MAX bytes */
    size_t inlen;
    int64_t line_free_ns; /* when the paced line is idle again */
    uint32_t pace_baud;
    bool streaming;
    uint64_t frame;
    int64_t t0_ns;
    int16_t *iq;
    FILE *iqf;
};

static int64_t mono_ns(void)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000000000LL + ts.tv_nsec;
}

static void sleep_until(int64_t t)
{
    for (;;) {
        int64_t d = t - mono_ns();
        if (d <= 0)
            return;
        struct timespec ts = { (time_t)(d / 1000000000LL), (long)(d % 1000000000LL) };
        nanosleep(&ts, NULL);
    }
}

static void vlog(struct emu *e, int level, const char *fmt, ...)
{
    if (e->o->verbose < level)
        return;
    va_list ap;
    va_start(ap, fmt);
    fprintf(stderr, "xm125-emu: ");
    vfprintf(stderr, fmt, ap);
    fprintf(stderr, "\n");
    va_end(ap);
}

/* Write bytes; with pacing, the line is busy for n * 10 / baud seconds. */
static int send_bytes(struct emu *e, const void *p, size_t n)
{
    if (e->pace_baud) {
        sleep_until(e->line_free_ns);
        int64_t now = mono_ns();
        int64_t start = e->line_free_ns > now ? e->line_free_ns : now;
        e->line_free_ns = start + (int64_t)((double)n * 10.0 * 1e9 / e->pace_baud);
    }
    return xm125_fd_write_all(e->fd, p, n);
}

static int sendf(struct emu *e, const char *fmt, ...)
{
    char b[4096];
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf(b, sizeof b, fmt, ap);
    va_end(ap);
    if (n < 0 || (size_t)n >= sizeof b)
        return -1;
    e->st->header_bytes += (uint64_t)n;
    vlog(e, 2, "-> %.*s", n > 0 && b[n - 1] == '\n' ? n - 1 : n, b);
    return send_bytes(e, b, (size_t)n);
}

static int reply_error(struct emu *e, const char *fmt, ...)
{
    char msg[200];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(msg, sizeof msg, fmt, ap);
    va_end(ap);
    e->st->errors++;
    snprintf(e->st->last_error, sizeof e->st->last_error, "%s", msg);
    vlog(e, 1, "error: %s", msg);
    /* A log message first, then the error, so the client's log handling is exercised. */
    if (sendf(e, "{\"status\":\"log\",\"level\":\"ERROR\",\"timestamp\":%u,\"module\":\"xm125-emu\",\"log\":\"%s\"}\n",
              (unsigned)((mono_ns() / 1000) & 0x7fffffff), msg) < 0)
        return -1;
    return sendf(e, "{\"status\":\"error\",\"message\":\"%s\"}\n", msg);
}

/* ---------------- setup parsing: exact key sets ---------------- */

static bool keys_exactly(const struct xj_doc *d, int32_t obj, const char *const *keys, size_t nk, const char **bad)
{
    if (obj < 0 || d->n[obj].type != XJ_OBJ)
        return false;
    size_t seen = 0;
    for (int32_t k = d->n[obj].child; k >= 0; k = d->n[d->n[k].next].next) {
        bool known = false;
        for (size_t i = 0; i < nk; i++)
            if (xj_str_eq(d, k, keys[i]))
                known = true;
        if (!known) {
            static _Thread_local char name[64];
            xj_str(d, k, name, sizeof name);
            *bad = name;
            return false;
        }
        seen++;
        if (d->n[k].next < 0)
            break;
    }
    if (seen != nk) {
        *bad = "(a required key is missing)";
        return false;
    }
    return true;
}

static bool get_float_strict(const struct xj_doc *d, int32_t obj, const char *key, double *out)
{
    int32_t v = xj_get(d, obj, key);
    /* json.dumps writes Python floats with a fraction or exponent: "0.0", "20.0" */
    if (v < 0 || d->n[v].type != XJ_NUM || d->n[v].is_int)
        return false;
    *out = d->n[v].num;
    return true;
}

static int idle_from(const struct xj_doc *d, int32_t v)
{
    if (xj_str_eq(d, v, "deep_sleep"))
        return XM125_IDLE_DEEP_SLEEP;
    if (xj_str_eq(d, v, "sleep"))
        return XM125_IDLE_SLEEP;
    if (xj_str_eq(d, v, "ready"))
        return XM125_IDLE_READY;
    return -1;
}

static int prf_from(const struct xj_doc *d, int32_t v)
{
    static const char *w[] = { "19_5_MHz", "15_6_MHz", "13_0_MHz", "8_7_MHz", "6_5_MHz", "5_2_MHz" };
    for (int i = 0; i < 6; i++)
        if (xj_str_eq(d, v, w[i]))
            return i;
    return -1;
}

static int handle_setup(struct emu *e, const struct xj_doc *d, int32_t root)
{
    static const char *top_u[] = { "groups", "update_rate", "cmd" }, *top[] = { "groups", "cmd" };
    static const char *sk[] = { "sweep_rate", "frame_rate", "continuous_sweep_mode", "double_buffering",
                                "inter_frame_idle_state", "inter_sweep_idle_state", "sweeps_per_frame", "subsweeps" };
    static const char *ss_latest[] = { "start_point", "num_points", "step_length", "profile", "hwaas", "receiver_gain",
                                       "enable_tx", "enable_loopback", "phase_enhancement", "iq_imbalance_compensation", "prf" };
    const char *bad = "";
    bool has_ur = xj_get(d, root, "update_rate") >= 0;
    if (!keys_exactly(d, root, has_ur ? top_u : top, has_ur ? 3 : 2, &bad))
        return reply_error(e, "setup: unexpected top-level key %s", bad);
    e->update_rate = -1;
    if (has_ur && !get_float_strict(d, root, "update_rate", &e->update_rate))
        return reply_error(e, "setup: update_rate must be a float");
    int32_t groups = xj_get(d, root, "groups");
    if (groups < 0 || d->n[groups].type != XJ_ARR || d->n[groups].count != 1)
        return reply_error(e, "setup: exactly one group expected");
    int32_t g0 = xj_at(d, groups, 0);
    if (g0 < 0 || d->n[g0].type != XJ_ARR || d->n[g0].count != 1)
        return reply_error(e, "setup: exactly one sensor per group expected");
    int32_t ent = xj_at(d, g0, 0);
    static const char *ek[] = { "sensor_id", "config" };
    if (!keys_exactly(d, ent, ek, 2, &bad))
        return reply_error(e, "setup: group entry key %s", bad);
    int64_t sid;
    if (!xj_get_i64(d, ent, "sensor_id", &sid) || sid != 1)
        return reply_error(e, "setup: sensor_id must be 1 (one sensor on an XM125)");
    int32_t sc = xj_get(d, ent, "config");
    if (!keys_exactly(d, sc, sk, 8, &bad))
        return reply_error(e, "setup: sensor config key %s", bad);
    struct xm125_sensor_config c;
    xm125_sensor_config_default(&c);
    int64_t spf;
    bool csm, dbuf;
    if (!get_float_strict(d, sc, "sweep_rate", &c.sweep_rate_hz) || !get_float_strict(d, sc, "frame_rate", &c.frame_rate_hz))
        return reply_error(e, "setup: sweep_rate and frame_rate must be floats");
    if (!xj_get_bool(d, sc, "continuous_sweep_mode", &csm) || !xj_get_bool(d, sc, "double_buffering", &dbuf) ||
        !xj_get_i64(d, sc, "sweeps_per_frame", &spf) || spf < 1 || spf > 0xFFFF)
        return reply_error(e, "setup: bad sensor config value");
    int ifs = idle_from(d, xj_get(d, sc, "inter_frame_idle_state")), iss = idle_from(d, xj_get(d, sc, "inter_sweep_idle_state"));
    if (ifs < 0 || iss < 0)
        return reply_error(e, "setup: bad idle state");
    c.continuous_sweep_mode = csm;
    c.double_buffering = dbuf;
    c.sweeps_per_frame = (uint16_t)spf;
    c.inter_frame_idle_state = (enum xm125_idle)ifs;
    c.inter_sweep_idle_state = (enum xm125_idle)iss;
    int32_t subs = xj_get(d, sc, "subsweeps");
    if (subs < 0 || d->n[subs].type != XJ_ARR || d->n[subs].count < 1 || d->n[subs].count > XM125_MAX_SUBSWEEPS)
        return reply_error(e, "setup: 1..4 subsweeps expected");
    c.num_subsweeps = d->n[subs].count;
    for (unsigned i = 0; i < c.num_subsweeps; i++) {
        int32_t s = xj_at(d, subs, i);
        size_t nkeys = e->o->iq_imb_key ? 11 : 10;
        const char *keys[11];
        size_t k = 0;
        for (size_t j = 0; j < 11; j++)
            if (e->o->iq_imb_key || strcmp(ss_latest[j], "iq_imbalance_compensation") != 0)
                keys[k++] = ss_latest[j];
        if (!keys_exactly(d, s, keys, nkeys, &bad))
            return reply_error(e, "setup: subsweep %u key %s", i, bad);
        int64_t sp, np, sl, pr, hw, rg;
        bool tx, lb, pe, iq = false;
        if (!xj_get_i64(d, s, "start_point", &sp) || !xj_get_i64(d, s, "num_points", &np) || !xj_get_i64(d, s, "step_length", &sl) ||
            !xj_get_i64(d, s, "profile", &pr) || !xj_get_i64(d, s, "hwaas", &hw) || !xj_get_i64(d, s, "receiver_gain", &rg) ||
            !xj_get_bool(d, s, "enable_tx", &tx) || !xj_get_bool(d, s, "enable_loopback", &lb) ||
            !xj_get_bool(d, s, "phase_enhancement", &pe) || (e->o->iq_imb_key && !xj_get_bool(d, s, "iq_imbalance_compensation", &iq)))
            return reply_error(e, "setup: subsweep %u has a value of the wrong type", i);
        int prf = prf_from(d, xj_get(d, s, "prf"));
        if (prf < 0)
            return reply_error(e, "setup: subsweep %u bad prf", i);
        if (np < 1 || np > 4095 || sl < 1 || sl > 0xFFFF || hw < 0 || hw > 0xFFFF || rg < 0 || rg > 255 || pr < 0 || pr > 255 ||
            sp < -100000 || sp > 100000)
            return reply_error(e, "setup: subsweep %u value out of range", i);
        struct xm125_subsweep *o = &c.subsweeps[i];
        o->start_point = (int32_t)sp;
        o->num_points = (uint16_t)np;
        o->step_length = (uint16_t)sl;
        o->profile = (uint8_t)pr;
        o->hwaas = (uint16_t)hw;
        o->receiver_gain = (uint8_t)rg;
        o->enable_tx = tx;
        o->enable_loopback = lb;
        o->phase_enhancement = pe;
        o->iq_imbalance_compensation = iq;
        o->prf = (enum xm125_prf)prf;
    }
    char why[160];
    if (xm125_sensor_config_validate(&c, why, sizeof why) != XM125_OK)
        return reply_error(e, "%s", why);
    e->cfg = c;
    e->st->setup_ok = true;
    e->st->frame_points = xm125_frame_points(&c);
    uint32_t sweep = e->st->frame_points / c.sweeps_per_frame;
    char off[64] = "", len[64] = "";
    size_t oo = 0, ol = 0;
    uint32_t acc = 0;
    for (unsigned i = 0; i < c.num_subsweeps; i++) {
        oo += (size_t)snprintf(off + oo, sizeof off - oo, "%s%u", i ? "," : "", (unsigned)acc);
        ol += (size_t)snprintf(len + ol, sizeof len - ol, "%s%u", i ? "," : "", (unsigned)c.subsweeps[i].num_points);
        acc += c.subsweeps[i].num_points;
    }
    uint32_t tick_period = c.frame_rate_hz > 0 ? (uint32_t)lround(e->o->ticks_per_second / c.frame_rate_hz) : 0;
    free(e->iq);
    e->iq = calloc(e->st->frame_points, 4);
    if (!e->iq)
        return -1;
    /* Response key order as in Acconeer's VALID_SERVER_RESPONSES example. */
    return sendf(e,
                 "{\"status\":\"ok\",\"tick_period\":%u,\"payload_size\":0,\"metadata\":[[{\"sweep_data_length\":%u,"
                 "\"frame_data_length\":%u,\"subsweep_data_offset\":[%s],\"subsweep_data_length\":[%s],"
                 "\"calibration_temperature\":%d,\"base_step_length_m\":0.0025,\"max_sweep_rate\":10000.0,"
                 "\"high_speed_mode\":false}]]}\n",
                 (unsigned)tick_period, (unsigned)sweep, (unsigned)e->st->frame_points, off, len, e->o->temperature);
}

/* ---------------- the synthetic pattern ---------------- */

static uint32_t xorshift(uint32_t *s)
{
    uint32_t x = *s ? *s : 0x9E3779B9u;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    return *s = x;
}

static int16_t clamp16(double v)
{
    long r = lround(v);
    return (int16_t)(r > 32767 ? 32767 : r < -32768 ? -32768 : r);
}

void xm125_emu_pattern(const struct xm125_emu_opts *o, const void *cfgp, uint64_t frame, int16_t *out)
{
    const struct xm125_sensor_config *c = cfgp;
    static const double fwhm[] = { 0.030, 0.055, 0.089, 0.129, 0.222 }; /* A121 datasheet Table 10 */
    const double lambda = 299792458.0 / 60.5e9;
    double fr = c->frame_rate_hz > 0 ? c->frame_rate_hz : 20.0, sr = c->sweep_rate_hz > 0 ? c->sweep_rate_hz : 1000.0;
    uint32_t seed = o->seed ^ (uint32_t)(frame * 0x9E3779B1u) ^ (uint32_t)(frame >> 32);
    size_t idx = 0;
    for (unsigned s = 0; s < c->sweeps_per_frame; s++) {
        double t = (double)frame / fr + s / sr;
        double d = o->target_m + o->breath_amp_m * sin(2 * M_PI * o->breath_hz * t);
        double ph = 4 * M_PI * d / lambda;
        for (unsigned i = 0; i < c->num_subsweeps; i++) {
            const struct xm125_subsweep *ss = &c->subsweeps[i];
            double sigma = fwhm[(ss->profile - 1) % 5] / 2;
            for (unsigned k = 0; k < ss->num_points; k++) {
                double r = (ss->start_point + (double)k * ss->step_length) * 2.5e-3;
                double env = exp(-((r - d) * (r - d)) / (sigma * sigma));
                double n1 = ((double)(xorshift(&seed) & 0xFFFF) / 32768.0 - 1.0) * o->noise;
                double n2 = ((double)(xorshift(&seed) & 0xFFFF) / 32768.0 - 1.0) * o->noise;
                out[2 * idx] = clamp16(o->amplitude * env * cos(ph) + n1);
                out[2 * idx + 1] = clamp16(o->amplitude * env * sin(ph) + n2);
                idx++;
            }
        }
    }
}

static int load_frame(struct emu *e)
{
    size_t n = (size_t)e->st->frame_points * 4;
    if (e->iqf) {
        size_t got = fread(e->iq, 1, n, e->iqf);
        if (got < n) {
            rewind(e->iqf);
            got = fread(e->iq, 1, n, e->iqf);
            if (got < n)
                return -1;
        }
#if defined(__BYTE_ORDER__) && __BYTE_ORDER__ == __ORDER_BIG_ENDIAN__
#error "the emulator assumes a little-endian host for --iq-file"
#endif
        return 0;
    }
    xm125_emu_pattern(e->o, &e->cfg, e->frame, e->iq);
    return 0;
}

static int send_frame(struct emu *e, bool delayed)
{
    if (load_frame(e) < 0)
        return reply_error(e, "iq file holds less than one frame");
    double secs = (double)(mono_ns() - e->t0_ns) / 1e9;
    uint32_t tick = e->o->tick0 + (uint32_t)(uint64_t)llround(secs * e->o->ticks_per_second);
    size_t n = (size_t)e->st->frame_points * 4;
    if (sendf(e, "{\"status\":\"ok\",\"result_info\":[[{\"tick\":%u,\"data_saturated\":false,\"temperature\":%d,"
                 "\"frame_delayed\":%s,\"calibration_needed\":false}]],\"payload_size\":%u}\n",
              (unsigned)tick, e->o->temperature, delayed ? "true" : "false", (unsigned)n) < 0)
        return -1;
    if (send_bytes(e, e->iq, n) < 0)
        return -1;
    e->st->frames++;
    e->st->delayed += delayed;
    e->st->payload_bytes += n;
    e->st->crc32 = xm125_crc32(e->st->crc32, e->iq, n);
    e->frame++;
    return 0;
}

/* ---------------- commands ---------------- */

static int handle_line(struct emu *e, const char *line, size_t len)
{
    static _Thread_local struct xj_doc doc;
    while (len && (line[len - 1] == '\n' || line[len - 1] == '\r'))
        len--;
    int32_t root = xj_parse(&doc, line, len);
    char cmd[40];
    if (root < 0 || !xj_get_str(&doc, root, "cmd", cmd, sizeof cmd)) {
        /* Not a command (e.g. boot messages on a shared console line): counted, ignored. */
        e->st->noise_lines++;
        vlog(e, 1, "ignored %zu bytes that are not a command", len);
        return 0;
    }
    e->st->commands++;
    vlog(e, 2, "<- %.*s", (int)len, line);
    static const char *k_cmd[] = { "cmd" };
    const char *bad;
    if (strcmp(cmd, "get_system_info") == 0 || strcmp(cmd, "get_sensor_info") == 0 || strcmp(cmd, "start_streaming") == 0 ||
        strcmp(cmd, "stop_streaming") == 0) {
        if (!keys_exactly(&doc, root, k_cmd, 1, &bad))
            return reply_error(e, "%s: unexpected key %s", cmd, bad);
    }
    if (strcmp(cmd, "get_system_info") == 0) {
        /* A client starting over (the previous one went away while streaming): the emulator's
         * choice is to stop the stream; what the real server does here is not documented. */
        e->streaming = false;
        return sendf(e, "{\"status\":\"ok\",\"system_info\":{\"rss_version\":\"%s\",\"sensor\":\"a121\",\"sensor_count\":1,"
                        "\"ticks_per_second\":%u,\"hw\":\"xm125\",\"max_baudrate\":%u}}\n",
                     e->o->rss_version, (unsigned)e->o->ticks_per_second, (unsigned)e->o->max_baudrate);
    }
    if (strcmp(cmd, "get_sensor_info") == 0)
        return sendf(e, "{\"status\":\"ok\",\"payload_size\":0,\"sensor_info\":[{\"connected\":true,\"serial\":\"EMU-0001\"}]}\n");
    if (strcmp(cmd, "set_uart_baudrate") == 0) {
        static const char *k_baud[] = { "cmd", "baudrate" };
        int64_t b;
        if (!keys_exactly(&doc, root, k_baud, 2, &bad) || !xj_get_i64(&doc, root, "baudrate", &b))
            return reply_error(e, "set_uart_baudrate: needs an integer baudrate");
        if (b < 1 || (uint64_t)b > e->o->max_baudrate)
            return reply_error(e, "baudrate %lld is above the maximum %u", (long long)b, (unsigned)e->o->max_baudrate);
        if (sendf(e, "{\"status\":\"ok\",\"payload_size\":0,\"message\":\"set baudrate\"}\n") < 0)
            return -1;
        sleep_until(e->line_free_ns);
        if (e->set_baud && e->set_baud(e->fd, (uint32_t)b, e->ud) < 0)
            return -1;
        e->st->baud = (uint32_t)b;
        if (e->o->line_baud && e->o->line_follows_baud)
            e->pace_baud = (uint32_t)b;
        return 0;
    }
    if (strcmp(cmd, "setup") == 0) {
        if (e->streaming)
            return reply_error(e, "setup while streaming");
        return handle_setup(e, &doc, root);
    }
    if (strcmp(cmd, "start_streaming") == 0) {
        if (!e->st->setup_ok)
            return reply_error(e, "start_streaming before setup");
        if (sendf(e, "{\"status\":\"start\",\"payload_size\":0,\"message\":\"Start streaming.\"}\n") < 0)
            return -1;
        e->streaming = true;
        e->st->started = true;
        /* Per streaming session, as the client counts them (xm125_start resets its stats). */
        e->st->frames = e->st->payload_bytes = e->st->delayed = 0;
        e->st->crc32 = 0;
        e->frame = 0;
        e->t0_ns = mono_ns();
        return 0;
    }
    if (strcmp(cmd, "stop_streaming") == 0) {
        e->streaming = false;
        if (sendf(e, "{\"status\":\"stop\",\"payload_size\":0,\"message\":\"Stop streaming.\"}\n") < 0)
            return -1;
        e->st->stopped = true;
        if (e->o->on_session_end)
            e->o->on_session_end(e->st, e->o->session_ud);
        return e->o->exit_on_stop ? 1 : 0;
    }
    return reply_error(e, "unknown command %s", cmd);
}

int xm125_emu_serve(int fd, const struct xm125_emu_opts *o, struct xm125_emu_stats *st,
                    int (*set_baud)(int, uint32_t, void *), void *ud)
{
    struct emu e;
    memset(&e, 0, sizeof e);
    memset(st, 0, sizeof *st);
    e.fd = fd;
    e.o = o;
    e.st = st;
    e.set_baud = set_baud;
    e.ud = ud;
    e.pace_baud = o->line_baud;
    st->baud = XM125_DEFAULT_BAUD;
    e.in = malloc(XM125_HEADER_MAX);
    if (!e.in)
        return -1;
    if (o->iq_file && !(e.iqf = fopen(o->iq_file, "rb"))) {
        fprintf(stderr, "xm125-emu: cannot open %s: %s\n", o->iq_file, strerror(errno));
        free(e.in);
        return -1;
    }
    int rc = 0;
    for (;;) {
        int timeout = -1;
        double period = 0;
        if (e.streaming) {
            if (o->max_frames && e.frame >= o->max_frames) {
                timeout = -1; /* wait for stop_streaming */
            } else {
                period = e.cfg.frame_rate_hz > 0 ? 1.0 / e.cfg.frame_rate_hz
                         : e.cfg.sweep_rate_hz > 0 ? e.cfg.sweeps_per_frame / e.cfg.sweep_rate_hz : 0.001;
                int64_t due = e.t0_ns + (int64_t)((double)e.frame * period * 1e9);
                int64_t wait = due - mono_ns();
                timeout = wait <= 0 ? 0 : (int)((wait + 999999) / 1000000);
            }
        }
        struct pollfd p = { fd, POLLIN, 0 };
        int r = poll(&p, 1, timeout);
        if (r < 0 && errno == EINTR)
            continue;
        if (r < 0) {
            rc = -1;
            break;
        }
        if (r > 0) {
            if (p.revents & (POLLIN | POLLHUP | POLLERR)) {
                if (e.inlen >= XM125_HEADER_MAX) { /* cannot happen: a full buffer is dropped below */
                    st->noise_lines++;
                    e.inlen = 0;
                }
                ssize_t k = read(fd, e.in + e.inlen, (size_t)XM125_HEADER_MAX - e.inlen);
                if (k <= 0) {
                    rc = st->stopped ? 0 : -1; /* end of input */
                    break;
                }
                e.inlen += (size_t)k;
                for (;;) {
                    char *nl = memchr(e.in, '\n', e.inlen);
                    if (!nl) {
                        if (e.inlen == XM125_HEADER_MAX) { /* an endless line of noise */
                            st->noise_lines++;
                            e.inlen = 0;
                        }
                        break;
                    }
                    size_t ln = (size_t)(nl - e.in) + 1;
                    int h = handle_line(&e, e.in, ln);
                    memmove(e.in, e.in + ln, e.inlen - ln);
                    e.inlen -= ln;
                    if (h < 0) {
                        rc = -1;
                        goto out;
                    }
                    if (h > 0) {
                        rc = 0;
                        goto out;
                    }
                }
            }
            continue;
        }
        /* timeout: a frame is due */
        if (e.streaming && !(o->max_frames && e.frame >= o->max_frames)) {
            int64_t due = e.t0_ns + (int64_t)((double)e.frame * period * 1e9);
            bool delayed = period > 0 && mono_ns() - due > (int64_t)(period * 1e9);
            if (send_frame(&e, delayed) < 0) {
                rc = -1;
                break;
            }
        }
    }
out:
    if (e.iqf)
        fclose(e.iqf);
    free(e.iq);
    free(e.in);
    return rc;
}
