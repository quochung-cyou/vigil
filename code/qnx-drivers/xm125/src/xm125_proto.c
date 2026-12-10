/* SPDX-License-Identifier: Apache-2.0
 * Exploration Server protocol: configuration, commands, versions, header parsing.
 * Every rule here cites the Exploration Tool file it was read from (../SOURCES.md). */
#include "xm125.h"
#include "xm125_json.h"

#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* ---------------- configuration ---------------- */

/* subsweep_config.py field defaults */
void xm125_subsweep_default(struct xm125_subsweep *s)
{
    memset(s, 0, sizeof *s);
    s->start_point = 80;
    s->num_points = 160;
    s->step_length = 1;
    s->profile = 3;
    s->hwaas = 8;
    s->receiver_gain = 16;
    s->enable_tx = true;
    s->prf = XM125_PRF_15_6_MHZ;
}

/* sensor_config.py __init__ defaults */
void xm125_sensor_config_default(struct xm125_sensor_config *c)
{
    memset(c, 0, sizeof *c);
    c->num_subsweeps = 1;
    xm125_subsweep_default(&c->subsweeps[0]);
    c->sweeps_per_frame = 1;
    c->inter_frame_idle_state = XM125_IDLE_DEEP_SLEEP;
    c->inter_sweep_idle_state = XM125_IDLE_READY;
}

/* config_enums.py PRF: wire name (_latest.py PRF_MAPPING) and maximum measurable distance */
static const struct {
    const char *wire;
    double mmd_m;
} prf_tab[] = {
    { "19_5_MHz", 3.1 }, { "15_6_MHz", 5.1 }, { "13_0_MHz", 7.0 },
    { "8_7_MHz", 12.7 }, { "6_5_MHz", 18.5 }, { "5_2_MHz", 24.3 },
};

/* _latest.py IDLE_STATE_MAPPING; deeper = smaller value (IdleState.is_deeper_than) */
static const char *idle_wire[] = { "deep_sleep", "sleep", "ready" };

uint32_t xm125_frame_points(const struct xm125_sensor_config *c)
{
    uint32_t pts = 0;
    for (unsigned i = 0; i < c->num_subsweeps && i < XM125_MAX_SUBSWEEPS; i++)
        pts += c->subsweeps[i].num_points;
    return pts * c->sweeps_per_frame;
}

static int why(char *out, size_t cap, const char *fmt, ...)
{
    if (out && cap) {
        va_list ap;
        va_start(ap, fmt);
        vsnprintf(out, cap, fmt, ap);
        va_end(ap);
    }
    return XM125_EINVAL;
}

int xm125_sensor_config_validate(const struct xm125_sensor_config *c, char *w, size_t cap)
{
    if (c->num_subsweeps < 1 || c->num_subsweeps > XM125_MAX_SUBSWEEPS)
        return why(w, cap, "Too many subsweeps: %u/%d", c->num_subsweeps, XM125_MAX_SUBSWEEPS);
    if (c->sweeps_per_frame < 1)
        return why(w, cap, "sweeps_per_frame must be >= 1");
    if (c->sweep_rate_hz < 0 || c->frame_rate_hz < 0 || isnan(c->sweep_rate_hz) || isnan(c->frame_rate_hz))
        return why(w, cap, "rates must be > 0 (or 0 for unlocked)");
    if ((unsigned)c->inter_frame_idle_state > 2 || (unsigned)c->inter_sweep_idle_state > 2)
        return why(w, cap, "bad idle state");
    /* _validate_idle_states: inter frame must be deeper than or equal to inter sweep */
    if (c->inter_frame_idle_state > c->inter_sweep_idle_state)
        return why(w, cap, "Inter frame idle state needs to be deeper or the same as inter sweep idle state");
    /* _validate_continuous_sweep_mode */
    if (c->continuous_sweep_mode) {
        if (c->frame_rate_hz != 0)
            return why(w, cap, "Frame rate must be unset to use continuous sweep mode.");
        if (c->sweep_rate_hz == 0)
            return why(w, cap, "Sweep rate must be set to use continuous sweep mode.");
        if (c->inter_frame_idle_state != c->inter_sweep_idle_state)
            return why(w, cap, "Inter sweep/frame idle states must be equal to use continuous sweep mode.");
    }
    /* _validate_sweep_and_frame_rate */
    if (c->sweep_rate_hz > 0 && c->frame_rate_hz > 0 &&
        c->frame_rate_hz > c->sweep_rate_hz / c->sweeps_per_frame)
        return why(w, cap, "The frame rate is set higher than what the sweep rate allows.");
    /* _validate_required_buffer_usage */
    uint32_t avail = c->double_buffering ? (XM125_BUFFER_POINTS / 2) - 1 : XM125_BUFFER_POINTS - 1;
    uint32_t need = xm125_frame_points(c);
    if (need > avail)
        return why(w, cap, "Required buffer size is too large: %u/%u.", need, avail);
    for (unsigned i = 0; i < c->num_subsweeps; i++) {
        const struct xm125_subsweep *s = &c->subsweeps[i];
        if (s->num_points < 1)
            return why(w, cap, "subsweep %u: num_points must be >= 1", i);
        if (s->hwaas < 1 || s->hwaas > XM125_MAX_HWAAS)
            return why(w, cap, "subsweep %u: HWAAS must be between 1 and 511 inclusive.", i);
        if (s->receiver_gain > XM125_MAX_RECEIVER_GAIN)
            return why(w, cap, "subsweep %u: receiver_gain must be between 0 and 23 inclusive.", i);
        if (s->profile < 1 || s->profile > 5)
            return why(w, cap, "subsweep %u: profile must be 1..5", i);
        if ((unsigned)s->prf > XM125_PRF_5_2_MHZ)
            return why(w, cap, "subsweep %u: bad PRF", i);
        if (s->enable_loopback && s->profile == 2)
            return why(w, cap, "subsweep %u: Enable loopback is incompatible with Profile 2.", i);
        if (s->prf == XM125_PRF_19_5_MHZ && s->profile != 1)
            return why(w, cap, "subsweep %u: 19.5 MHz PRF is only compatible with profile 1.", i);
        double end_m = (s->start_point + (double)(s->num_points - 1) * s->step_length) * 2.5e-3;
        if (end_m > prf_tab[s->prf].mmd_m)
            return why(w, cap, "subsweep %u: PRF is too high for the measuring end point (%.3fm)", i, end_m);
        if (s->start_point < -275)
            return why(w, cap, "subsweep %u: Start point must be larger than or equal to -275", i);
        if (s->step_length < 1)
            return why(w, cap, "subsweep %u: step_length must be >= 1", i);
    }
    return XM125_OK;
}

/* ---------------- Python float repr ---------------- */

int xm125_format_pyfloat(double v, char *out, size_t cap)
{
    if (!isfinite(v))
        return XM125_EINVAL;
    if (v == 0) {
        int n = snprintf(out, cap, "%s", signbit(v) ? "-0.0" : "0.0");
        return (n < 0 || (size_t)n >= cap) ? XM125_ESPACE : n;
    }
    /* Shortest digits that round-trip, like repr(). */
    char e[40];
    int prec;
    for (prec = 0; prec < 17; prec++) {
        snprintf(e, sizeof e, "%.*e", prec, v);
        if (strtod(e, NULL) == v)
            break;
    }
    /* e = [-]D[.DDD]e[+-]XX */
    const char *p = e;
    bool neg = false;
    if (*p == '-') {
        neg = true;
        p++;
    }
    char digits[24];
    size_t nd = 0;
    while (*p && *p != 'e') {
        if (*p != '.')
            digits[nd++] = *p;
        p++;
    }
    while (nd > 1 && digits[nd - 1] == '0')
        nd--;
    digits[nd] = 0;
    int exp10 = atoi(p + 1);
    char buf[64];
    size_t o = 0;
    if (neg)
        buf[o++] = '-';
    if (exp10 < -4 || exp10 >= 16) {
        buf[o++] = digits[0];
        if (nd > 1) {
            buf[o++] = '.';
            memcpy(buf + o, digits + 1, nd - 1);
            o += nd - 1;
        }
        o += (size_t)snprintf(buf + o, sizeof buf - o, "e%c%02d", exp10 < 0 ? '-' : '+', abs(exp10));
    } else if (exp10 >= 0) {
        for (int k = 0; k <= exp10; k++)
            buf[o++] = (size_t)k < nd ? digits[k] : '0';
        buf[o++] = '.';
        if ((size_t)exp10 + 1 < nd) {
            memcpy(buf + o, digits + exp10 + 1, nd - (size_t)exp10 - 1);
            o += nd - (size_t)exp10 - 1;
        } else {
            buf[o++] = '0';
        }
    } else {
        buf[o++] = '0';
        buf[o++] = '.';
        for (int k = 0; k < -exp10 - 1; k++)
            buf[o++] = '0';
        memcpy(buf + o, digits, nd);
        o += nd;
    }
    buf[o] = 0;
    if (o + 1 > cap)
        return XM125_ESPACE;
    memcpy(out, buf, o + 1);
    return (int)o;
}

/* ---------------- commands (communication_protocol/protocol.py) ---------------- */

static int lit_cmd(char *out, size_t cap, const char *s)
{
    size_t n = strlen(s);
    if (n + 1 > cap)
        return XM125_ESPACE;
    memcpy(out, s, n + 1);
    return (int)n;
}

int xm125_cmd_get_system_info(char *out, size_t cap) { return lit_cmd(out, cap, "{\"cmd\":\"get_system_info\"}\n"); }
int xm125_cmd_get_sensor_info(char *out, size_t cap) { return lit_cmd(out, cap, "{\"cmd\":\"get_sensor_info\"}\n"); }
int xm125_cmd_start_streaming(char *out, size_t cap) { return lit_cmd(out, cap, "{\"cmd\":\"start_streaming\"}\n"); }
int xm125_cmd_stop_streaming(char *out, size_t cap) { return lit_cmd(out, cap, "{\"cmd\":\"stop_streaming\"}\n"); }

int xm125_cmd_set_uart_baudrate(char *out, size_t cap, uint32_t baudrate)
{
    int n = snprintf(out, cap, "{\"cmd\":\"set_uart_baudrate\",\"baudrate\":%u}\n", (unsigned)baudrate);
    return (n < 0 || (size_t)n >= cap) ? XM125_ESPACE : n;
}

struct sb {
    char *p;
    size_t cap, n;
    bool over;
};

static void sb_add(struct sb *b, const char *fmt, ...)
{
    if (b->over)
        return;
    va_list ap;
    va_start(ap, fmt);
    int k = vsnprintf(b->p + b->n, b->cap - b->n, fmt, ap);
    va_end(ap);
    if (k < 0 || (size_t)k >= b->cap - b->n) {
        b->over = true;
        return;
    }
    b->n += (size_t)k;
}

static void sb_float(struct sb *b, double v)
{
    char f[40];
    if (xm125_format_pyfloat(v, f, sizeof f) < 0) {
        b->over = true;
        return;
    }
    sb_add(b, "%s", f);
}

static const char *jb(bool v) { return v ? "true" : "false"; }

/* _latest.py setup_command: session_config.to_dict() (groups, extended, update_rate),
 * extended popped, update_rate dropped when None, enums translated, None rates -> 0.0,
 * groups as [[{"sensor_id": id, "config": cfg}]], then "cmd":"setup";
 * json.dumps(separators=(",", ":")) + "\n". Sensor keys in SensorConfig.to_dict()
 * order, subsweep keys in attrs field order. _no_iq_imb_comp.py drops
 * iq_imbalance_compensation (and refuses it when set). */
int xm125_cmd_setup(char *out, size_t cap, enum xm125_protocol proto, unsigned sensor_id,
                    const struct xm125_sensor_config *c, double update_rate_hz)
{
    if (proto == XM125_PROTO_TOO_OLD)
        return XM125_ENOSYS;
    if (proto == XM125_PROTO_NO_IQ_IMB_COMP)
        for (unsigned i = 0; i < c->num_subsweeps; i++)
            if (c->subsweeps[i].iq_imbalance_compensation)
                return XM125_ENOSYS;
    struct sb b = { out, cap, 0, false };
    sb_add(&b, "{\"groups\":[[{\"sensor_id\":%u,\"config\":{\"sweep_rate\":", sensor_id);
    sb_float(&b, c->sweep_rate_hz);
    sb_add(&b, ",\"frame_rate\":");
    sb_float(&b, c->frame_rate_hz);
    sb_add(&b, ",\"continuous_sweep_mode\":%s,\"double_buffering\":%s", jb(c->continuous_sweep_mode), jb(c->double_buffering));
    sb_add(&b, ",\"inter_frame_idle_state\":\"%s\",\"inter_sweep_idle_state\":\"%s\"",
           idle_wire[c->inter_frame_idle_state % 3], idle_wire[c->inter_sweep_idle_state % 3]);
    sb_add(&b, ",\"sweeps_per_frame\":%u,\"subsweeps\":[", (unsigned)c->sweeps_per_frame);
    for (unsigned i = 0; i < c->num_subsweeps; i++) {
        const struct xm125_subsweep *s = &c->subsweeps[i];
        sb_add(&b, "%s{\"start_point\":%d,\"num_points\":%u,\"step_length\":%u,\"profile\":%u,\"hwaas\":%u,\"receiver_gain\":%u",
               i ? "," : "", (int)s->start_point, (unsigned)s->num_points, (unsigned)s->step_length, (unsigned)s->profile,
               (unsigned)s->hwaas, (unsigned)s->receiver_gain);
        sb_add(&b, ",\"enable_tx\":%s,\"enable_loopback\":%s,\"phase_enhancement\":%s", jb(s->enable_tx),
               jb(s->enable_loopback), jb(s->phase_enhancement));
        if (proto == XM125_PROTO_LATEST)
            sb_add(&b, ",\"iq_imbalance_compensation\":%s", jb(s->iq_imbalance_compensation));
        sb_add(&b, ",\"prf\":\"%s\"}", prf_tab[s->prf % 6].wire);
    }
    sb_add(&b, "]}}]]");
    if (update_rate_hz >= 0) {
        sb_add(&b, ",\"update_rate\":");
        sb_float(&b, update_rate_hz);
    }
    sb_add(&b, ",\"cmd\":\"setup\"}\n");
    return b.over ? XM125_ESPACE : (int)b.n;
}

/* ---------------- versions (_core/version_parsing.py, _factory.py) ---------------- */

static bool digits_at(const char **p, unsigned *out)
{
    const char *s = *p;
    if (*s < '0' || *s > '9')
        return false;
    unsigned long v = strtoul(s, (char **)p, 10);
    *out = (unsigned)v;
    return true;
}

int xm125_parse_version(const char *s, struct xm125_version *v)
{
    memset(v, 0, sizeof *v);
    /* release line: a\d(\d\d)? */
    if (s[0] != 'a' || s[1] < '0' || s[1] > '9')
        return XM125_EINVAL;
    size_t rl = 2;
    if (s[2] >= '0' && s[2] <= '9' && s[3] >= '0' && s[3] <= '9')
        rl = 4;
    memcpy(v->release_line, s, rl);
    v->release_line[rl] = 0;
    const char *p = s + rl;
    if (p[0] != '-' || p[1] != 'v')
        return XM125_EINVAL;
    p += 2;
    if (!digits_at(&p, &v->major) || *p++ != '.' || !digits_at(&p, &v->minor) || *p++ != '.' ||
        !digits_at(&p, &v->micro))
        return XM125_EINVAL;
    if (strncmp(p, "-rc", 3) == 0 && p[3] >= '0' && p[3] <= '9') {
        p += 3;
        v->pre = true;
        digits_at(&p, &v->pre_number);
    }
    /* -E-gF */
    if (p[0] == '-' && p[1] >= '0' && p[1] <= '9') {
        const char *q = p + 1;
        unsigned dev = 0;
        digits_at(&q, &dev);
        if (q[0] == '-' && q[1] == 'g' &&
            ((q[2] >= '0' && q[2] <= '9') || (q[2] >= 'a' && q[2] <= 'z') || (q[2] >= 'A' && q[2] <= 'Z') || q[2] == '_')) {
            v->dev = true;
            v->dev_number = dev;
            v->local = true;
            /* "the smallest version part (D if present, otherwise C) is bumped" */
            if (v->pre)
                v->pre_number++;
            else
                v->micro++;
        }
    }
    return XM125_OK;
}

/* PEP 440 order for release[.devN] | release rcN[.devM] | release, then local. */
int xm125_version_cmp(const struct xm125_version *a, const struct xm125_version *b)
{
    unsigned ra[3] = { a->major, a->minor, a->micro }, rb[3] = { b->major, b->minor, b->micro };
    for (int i = 0; i < 3; i++)
        if (ra[i] != rb[i])
            return ra[i] < rb[i] ? -1 : 1;
    /* phase: dev-only release < pre-release < final release */
    int pa = a->pre ? 1 : (a->dev ? 0 : 2), pb = b->pre ? 1 : (b->dev ? 0 : 2);
    if (pa != pb)
        return pa < pb ? -1 : 1;
    if (pa == 1 && a->pre_number != b->pre_number)
        return a->pre_number < b->pre_number ? -1 : 1;
    /* within a phase: a .devN sorts before no .dev */
    unsigned long long da = a->dev ? a->dev_number : ~0ULL, db = b->dev ? b->dev_number : ~0ULL;
    if (pa == 0) {
        da = a->dev_number;
        db = b->dev_number;
    }
    if (da != db)
        return da < db ? -1 : 1;
    if (a->local != b->local)
        return a->local ? 1 : -1;
    return 0;
}

static struct xm125_version mk(unsigned M, unsigned m, unsigned u, unsigned dev)
{
    struct xm125_version v;
    memset(&v, 0, sizeof v);
    v.major = M;
    v.minor = m;
    v.micro = u;
    v.dev = true;
    v.dev_number = dev;
    return v;
}

enum xm125_protocol xm125_protocol_for(const struct xm125_version *v)
{
    struct xm125_version latest = mk(1, 9, 1, 84), no_iq = mk(0, 7, 1, 37);
    if (strcmp(v->release_line, "a121") != 0)
        return XM125_PROTO_TOO_OLD;
    if (xm125_version_cmp(v, &latest) >= 0)
        return XM125_PROTO_LATEST;
    if (xm125_version_cmp(v, &no_iq) >= 0)
        return XM125_PROTO_NO_IQ_IMB_COMP;
    return XM125_PROTO_TOO_OLD;
}

/* ---------------- ticks (_core/communication/unwrap_ticks.py) ---------------- */

int xm125_unwrap_ticks(uint64_t *t, size_t n, uint64_t limit, bool *have_min, uint64_t *min_tick)
{
    if (n == 0)
        return XM125_OK;
    uint64_t lo = t[0], hi = t[0];
    for (size_t i = 0; i < n; i++) {
        if (t[i] >= limit)
            return XM125_EINVAL;
        if (t[i] < lo)
            lo = t[i];
        if (t[i] > hi)
            hi = t[i];
    }
    if (hi - lo > limit / 2)
        for (size_t i = 0; i < n; i++)
            if (t[i] < limit / 2)
                t[i] += limit;
    if (*have_min) {
        /* num_wraps = max((minimum_tick - tick - 1) // limit + 1); Python floor division */
        int64_t wraps = INT64_MIN;
        for (size_t i = 0; i < n; i++) {
            int64_t num = (int64_t)*min_tick - (int64_t)t[i] - 1;
            int64_t q = num >= 0 ? num / (int64_t)limit : -((-num + (int64_t)limit - 1) / (int64_t)limit);
            if (q + 1 > wraps)
                wraps = q + 1;
        }
        for (size_t i = 0; i < n; i++)
            t[i] = (uint64_t)((int64_t)t[i] + wraps * (int64_t)limit);
    }
    uint64_t mx = t[0];
    for (size_t i = 1; i < n; i++)
        if (t[i] > mx)
            mx = t[i];
    *have_min = true;
    *min_tick = mx;
    return XM125_OK;
}

/* ---------------- header parsing ---------------- */

const char *xm125_msg_kind_name(enum xm125_msg_kind k)
{
    static const char *names[] = { "EmptyResult", "SetBaudrate", "Error", "Log", "Result", "SystemInfo",
                                   "SensorInfo", "Setup", "StartStreaming", "StopStreaming", "Unknown" };
    return (unsigned)k <= XM125_MSG_UNKNOWN ? names[k] : "?";
}

static bool status_is(const struct xj_doc *d, int32_t root, const char *s)
{
    return xj_str_eq(d, xj_get(d, root, "status"), s);
}

static int parse_result(const struct xj_doc *d, int32_t root, struct xm125_msg *m)
{
    int32_t ri = xj_get(d, root, "result_info");
    if (ri < 0 || d->n[ri].type != XJ_ARR)
        return XM125_EPROTO;
    int32_t g0 = xj_at(d, ri, 0);
    if (g0 < 0 || d->n[g0].type != XJ_ARR || d->n[g0].count < 1)
        return XM125_EPROTO;
    m->num_results = d->n[g0].count;
    int32_t e = xj_at(d, g0, 0);
    uint64_t tick;
    int64_t temp;
    if (!xj_get_u64(d, e, "tick", &tick) || tick > 0xFFFFFFFFULL || !xj_get_bool(d, e, "data_saturated", &m->result.data_saturated) ||
        !xj_get_bool(d, e, "frame_delayed", &m->result.frame_delayed) ||
        !xj_get_bool(d, e, "calibration_needed", &m->result.calibration_needed) || !xj_get_i64(d, e, "temperature", &temp))
        return XM125_EPROTO;
    m->result.tick = (uint32_t)tick;
    m->result.temperature = (int)temp;
    return XM125_OK;
}

static int parse_setup(const struct xj_doc *d, int32_t root, struct xm125_msg *m)
{
    uint64_t tp;
    int32_t md = xj_get(d, root, "metadata");
    int32_t g0 = xj_at(d, md, 0);
    int32_t e = xj_at(d, g0, 0);
    if (e < 0 || !xj_get_u64(d, root, "tick_period", &tp))
        return XM125_EPROTO;
    struct xm125_metadata *o = &m->metadata;
    uint64_t fdl, sdl;
    int64_t ct;
    if (!xj_get_u64(d, e, "frame_data_length", &fdl) || !xj_get_u64(d, e, "sweep_data_length", &sdl) ||
        !xj_get_i64(d, e, "calibration_temperature", &ct) || !xj_get_num(d, e, "base_step_length_m", &o->base_step_length_m) ||
        !xj_get_num(d, e, "max_sweep_rate", &o->max_sweep_rate))
        return XM125_EPROTO;
    int32_t off = xj_get(d, e, "subsweep_data_offset"), len = xj_get(d, e, "subsweep_data_length");
    if (off < 0 || len < 0 || d->n[off].type != XJ_ARR || d->n[len].type != XJ_ARR || d->n[off].count != d->n[len].count ||
        d->n[off].count < 1 || d->n[off].count > XM125_MAX_SUBSWEEPS)
        return XM125_EPROTO;
    o->num_subsweeps = d->n[off].count;
    for (unsigned i = 0; i < o->num_subsweeps; i++) {
        int32_t a = xj_at(d, off, i), b = xj_at(d, len, i);
        if (d->n[a].type != XJ_NUM || !d->n[a].is_int || d->n[b].type != XJ_NUM || !d->n[b].is_int)
            return XM125_EPROTO;
        o->subsweep_data_offset[i] = (uint32_t)d->n[a].i64;
        o->subsweep_data_length[i] = (uint32_t)d->n[b].i64;
    }
    bool hs;
    o->high_speed_mode = xj_get_bool(d, e, "high_speed_mode", &hs) ? (hs ? 1 : 0) : -1;
    o->frame_data_length = (uint32_t)fdl;
    o->sweep_data_length = (uint32_t)sdl;
    o->calibration_temperature = (int)ct;
    o->tick_period = (uint32_t)tp;
    return XM125_OK;
}

static int parse_system_info(const struct xj_doc *d, int32_t root, struct xm125_msg *m)
{
    int32_t si = xj_get(d, root, "system_info");
    struct xm125_system_info *o = &m->system_info;
    uint64_t sc, tps, mb;
    if (si < 0 || d->n[si].type != XJ_OBJ)
        return XM125_EPROTO;
    /* exploration_client.py reads rss_version, sensor_count, ticks_per_second (KeyError otherwise) */
    if (!xj_get_str(d, si, "rss_version", o->rss_version, sizeof o->rss_version) ||
        !xj_get_u64(d, si, "sensor_count", &sc) || !xj_get_u64(d, si, "ticks_per_second", &tps) || tps == 0 ||
        tps > 0xFFFFFFFFULL)
        return XM125_EPROTO;
    if (!xj_get_str(d, si, "sensor", o->sensor, sizeof o->sensor))
        o->sensor[0] = 0;
    if (!xj_get_str(d, si, "hw", o->hw, sizeof o->hw))
        o->hw[0] = 0;
    o->max_baudrate = xj_get_u64(d, si, "max_baudrate", &mb) && mb <= 0xFFFFFFFFULL ? (uint32_t)mb : 0;
    o->sensor_count = (unsigned)sc;
    o->ticks_per_second = (uint32_t)tps;
    return XM125_OK;
}

static int parse_sensor_info(const struct xj_doc *d, int32_t root, struct xm125_msg *m)
{
    int32_t a = xj_get(d, root, "sensor_info");
    if (a < 0 || d->n[a].type != XJ_ARR)
        return XM125_EPROTO;
    m->num_sensors = d->n[a].count;
    m->connected_mask = 0;
    for (uint32_t i = 0; i < d->n[a].count && i < 32; i++) {
        bool conn;
        if (!xj_get_bool(d, xj_at(d, a, i), "connected", &conn))
            return XM125_EPROTO;
        if (conn)
            m->connected_mask |= 1u << i;
    }
    return XM125_OK;
}

int xm125_parse_header(const char *line, size_t len, struct xm125_msg *m)
{
    static _Thread_local struct xj_doc doc; /* about 48 kB; one per thread */
    struct xj_doc *d = &doc;
    memset(m, 0, sizeof *m);
    m->kind = XM125_MSG_UNKNOWN;
    while (len > 0 && (line[len - 1] == '\n' || line[len - 1] == '\r'))
        len--;
    int32_t root = xj_parse(d, line, len);
    if (root < 0 || d->n[root].type != XJ_OBJ)
        return XM125_EPROTO;
    uint64_t ps;
    if (xj_get(d, root, "payload_size") >= 0) {
        if (!xj_get_u64(d, root, "payload_size", &ps) || ps > 0x7FFFFFFFULL)
            return XM125_EPROTO;
        m->has_payload_size = true;
        m->payload_size = (uint32_t)ps;
    }
    /* Order of PARSERS in exploration_protocol/_latest.py parse_message. */
    int32_t ri = xj_get(d, root, "result_info");
    if (m->has_payload_size && m->payload_size == 0 && ri >= 0 && d->n[ri].type == XJ_ARR && d->n[ri].count == 0) {
        m->kind = XM125_MSG_EMPTY_RESULT;
        return XM125_OK;
    }
    if (status_is(d, root, "ok") && xj_str_eq(d, xj_get(d, root, "message"), "set baudrate")) {
        m->kind = XM125_MSG_SET_BAUDRATE;
        return XM125_OK;
    }
    if (status_is(d, root, "error")) {
        m->kind = XM125_MSG_ERROR;
        if (!xj_get_str(d, root, "message", m->text, sizeof m->text))
            snprintf(m->text, sizeof m->text, "(no message)");
        return XM125_OK;
    }
    if (status_is(d, root, "log")) {
        char module[64] = "", log[160] = "";
        m->kind = XM125_MSG_LOG;
        xj_get_str(d, root, "level", m->log_level, sizeof m->log_level);
        xj_get_str(d, root, "module", module, sizeof module);
        xj_get_str(d, root, "log", log, sizeof log);
        snprintf(m->text, sizeof m->text, "%s %s: %s", m->log_level, module, log);
        return XM125_OK;
    }
    if (ri >= 0) {
        m->kind = XM125_MSG_RESULT;
        return parse_result(d, root, m);
    }
    if (xj_get(d, root, "system_info") >= 0) {
        m->kind = XM125_MSG_SYSTEM_INFO;
        return parse_system_info(d, root, m);
    }
    if (xj_get(d, root, "sensor_info") >= 0) {
        m->kind = XM125_MSG_SENSOR_INFO;
        return parse_sensor_info(d, root, m);
    }
    if (xj_get(d, root, "metadata") >= 0) {
        m->kind = XM125_MSG_SETUP;
        return parse_setup(d, root, m);
    }
    if (status_is(d, root, "start")) {
        m->kind = XM125_MSG_START;
        return XM125_OK;
    }
    if (status_is(d, root, "stop")) {
        m->kind = XM125_MSG_STOP;
        return XM125_OK;
    }
    return XM125_OK; /* XM125_MSG_UNKNOWN */
}

/* ---------------- misc ---------------- */

uint32_t xm125_crc32(uint32_t crc, const void *data, size_t n)
{
    const uint8_t *p = data;
    crc = ~crc;
    while (n--) {
        crc ^= *p++;
        for (int k = 0; k < 8; k++)
            crc = (crc >> 1) ^ (0xEDB88320u & (uint32_t)-(int32_t)(crc & 1));
    }
    return ~crc;
}

double xm125_link_load(const struct xm125_sensor_config *c, uint32_t baud, double header_bytes)
{
    if (baud == 0 || c->frame_rate_hz <= 0)
        return -1;
    double bytes_per_frame = header_bytes + 4.0 * xm125_frame_points(c);
    return bytes_per_frame * c->frame_rate_hz * 10.0 / baud;
}
