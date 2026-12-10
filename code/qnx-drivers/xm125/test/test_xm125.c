/* SPDX-License-Identifier: Apache-2.0
 * Tests for libxm125 and xm125-emu. Vectors marked [A] are Acconeer's own:
 * the expected command bytes, configurations, server responses, version
 * strings and tick examples from the Exploration Tool's unit tests and
 * docstrings (../../SOURCES.md lists the files and their sha256). Vectors
 * marked [D] are derived here from Acconeer's code (key order, float format).
 */
#define _GNU_SOURCE
#include "../emu/xm125_emu.h"
#include "../src/xm125_json.h"
#include "xm125.h"
#include "xm125_serial.h"

#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static int failures, checks;

#define CHECK(cond, ...)                                                                                                \
    do {                                                                                                               \
        checks++;                                                                                                      \
        if (!(cond)) {                                                                                                 \
            failures++;                                                                                                \
            fprintf(stderr, "FAIL %s:%d: ", __FILE__, __LINE__);                                                       \
            fprintf(stderr, __VA_ARGS__);                                                                              \
            fprintf(stderr, "\n");                                                                                     \
        }                                                                                                              \
    } while (0)

static void check_str(const char *got, const char *want, const char *what)
{
    CHECK(strcmp(got, want) == 0, "%s:\n  got  %s\n  want %s", what, got, want);
}

/* ---- commands [A] test_exploration_protocol.py TestLatestExplorationProtocolCommands ---- */
static void test_commands(void)
{
    char b[256];
    xm125_cmd_get_system_info(b, sizeof b);
    check_str(b, "{\"cmd\":\"get_system_info\"}\n", "get_system_info");
    xm125_cmd_get_sensor_info(b, sizeof b);
    check_str(b, "{\"cmd\":\"get_sensor_info\"}\n", "get_sensor_info");
    xm125_cmd_start_streaming(b, sizeof b);
    check_str(b, "{\"cmd\":\"start_streaming\"}\n", "start_streaming");
    xm125_cmd_stop_streaming(b, sizeof b);
    check_str(b, "{\"cmd\":\"stop_streaming\"}\n", "stop_streaming");
    xm125_cmd_set_uart_baudrate(b, sizeof b, 0);
    check_str(b, "{\"cmd\":\"set_uart_baudrate\",\"baudrate\":0}\n", "set_uart_baudrate(0)");
    xm125_cmd_set_uart_baudrate(b, sizeof b, 921600);
    check_str(b, "{\"cmd\":\"set_uart_baudrate\",\"baudrate\":921600}\n", "set_uart_baudrate(921600)");
    CHECK(xm125_cmd_get_system_info(b, 10) == XM125_ESPACE, "short buffer");
}

/* ---- setup [A] test_setup_command: the config that "explicitly sets all fields" ---- */
static void acconeer_test_config(struct xm125_sensor_config *c)
{
    xm125_sensor_config_default(c);
    struct xm125_subsweep *s = &c->subsweeps[0];
    s->start_point = 0;
    s->num_points = 10;
    s->step_length = 1;
    s->profile = 1;
    s->hwaas = 1;
    s->receiver_gain = 1;
    s->enable_tx = true;
    s->enable_loopback = false;
    s->phase_enhancement = false;
    s->iq_imbalance_compensation = false;
    s->prf = XM125_PRF_6_5_MHZ;
    c->sweeps_per_frame = 1;
    c->sweep_rate_hz = 0; /* None */
    c->frame_rate_hz = 0; /* None */
    c->continuous_sweep_mode = false;
    c->double_buffering = false;
    c->inter_frame_idle_state = XM125_IDLE_DEEP_SLEEP;
    c->inter_sweep_idle_state = XM125_IDLE_READY;
}

static void test_setup_command(void)
{
    struct xm125_sensor_config c;
    acconeer_test_config(&c);
    char b[2048];
    /* [D] the bytes json.dumps(separators=(",", ":")) writes for Acconeer's expected_dict, keys in
     * the order setup_command builds them; update_rate is a float (validate_float). */
    const char *body =
        "{\"groups\":[[{\"sensor_id\":1,\"config\":{\"sweep_rate\":0.0,\"frame_rate\":0.0,\"continuous_sweep_mode\":false,"
        "\"double_buffering\":false,\"inter_frame_idle_state\":\"deep_sleep\",\"inter_sweep_idle_state\":\"ready\","
        "\"sweeps_per_frame\":1,\"subsweeps\":[{\"start_point\":0,\"num_points\":10,\"step_length\":1,\"profile\":1,"
        "\"hwaas\":1,\"receiver_gain\":1,\"enable_tx\":true,\"enable_loopback\":false,\"phase_enhancement\":false,"
        "\"iq_imbalance_compensation\":false,\"prf\":\"6_5_MHz\"}]}}]]";
    char want[2048];
    snprintf(want, sizeof want, "%s,\"update_rate\":20.0,\"cmd\":\"setup\"}\n", body);
    int n = xm125_cmd_setup(b, sizeof b, XM125_PROTO_LATEST, 1, &c, 20);
    CHECK(n > 0, "setup length");
    check_str(b, want, "setup, update_rate 20");
    snprintf(want, sizeof want, "%s,\"cmd\":\"setup\"}\n", body);
    xm125_cmd_setup(b, sizeof b, XM125_PROTO_LATEST, 1, &c, -1);
    check_str(b, want, "setup, update_rate None");

    /* [A] the same command decodes to Acconeer's expected_dict values */
    static struct xj_doc d;
    int32_t root = xj_parse(&d, b, strlen(b) - 1);
    CHECK(root >= 0, "setup is JSON");
    CHECK(xj_str_eq(&d, xj_get(&d, root, "cmd"), "setup"), "cmd");
    CHECK(xj_get(&d, root, "update_rate") < 0, "no update_rate when None");
    int32_t ent = xj_at(&d, xj_at(&d, xj_get(&d, root, "groups"), 0), 0);
    int64_t v;
    CHECK(xj_get_i64(&d, ent, "sensor_id", &v) && v == 1, "sensor_id");
    int32_t cfg = xj_get(&d, ent, "config");
    double f;
    CHECK(xj_get_num(&d, cfg, "sweep_rate", &f) && f == 0.0, "sweep_rate 0.0");
    CHECK(xj_str_eq(&d, xj_get(&d, cfg, "inter_frame_idle_state"), "deep_sleep"), "idle");
    int32_t ss = xj_at(&d, xj_get(&d, cfg, "subsweeps"), 0);
    CHECK(xj_get_i64(&d, ss, "num_points", &v) && v == 10, "num_points");
    CHECK(xj_str_eq(&d, xj_get(&d, ss, "prf"), "6_5_MHz"), "prf");
    CHECK(d.n[ss].count == 11, "11 subsweep keys, got %u", d.n[ss].count);

    /* [A] _no_iq_imb_comp.py: the key is dropped, and a set flag is refused */
    xm125_cmd_setup(b, sizeof b, XM125_PROTO_NO_IQ_IMB_COMP, 1, &c, -1);
    CHECK(strstr(b, "iq_imbalance_compensation") == NULL, "no-iq variant drops the key");
    CHECK(strstr(b, "\"phase_enhancement\":false,\"prf\":\"6_5_MHz\"") != NULL, "no-iq order");
    c.subsweeps[0].iq_imbalance_compensation = true;
    CHECK(xm125_cmd_setup(b, sizeof b, XM125_PROTO_NO_IQ_IMB_COMP, 1, &c, -1) == XM125_ENOSYS, "no-iq refuses iq_imb=true");
    CHECK(xm125_cmd_setup(b, sizeof b, XM125_PROTO_TOO_OLD, 1, &c, -1) == XM125_ENOSYS, "too old");
    CHECK(xm125_cmd_setup(b, 100, XM125_PROTO_LATEST, 1, &c, -1) == XM125_ESPACE, "short buffer");
}

/* ---- Python float repr [D] (json.dumps of float) ---- */
static void test_pyfloat(void)
{
    static const struct {
        double v;
        const char *s;
    } t[] = {
        { 0.0, "0.0" },        { 20.0, "20.0" },     { 1000.0, "1000.0" }, { 0.0025, "0.0025" }, { 1e-05, "1e-05" },
        { 0.0001, "0.0001" },  { 0.1, "0.1" },       { 13.5, "13.5" },     { 1e16, "1e+16" },    { 1.5e16, "1.5e+16" },
        { 123456789.0, "123456789.0" }, { 9999999999999998.0, "9999999999999998.0" }, { -2.5, "-2.5" },
        { 0.3, "0.3" },        { 1.0 / 3.0, "0.3333333333333333" }, { 2e-7, "2e-07" },
    };
    char b[40];
    for (size_t i = 0; i < sizeof t / sizeof t[0]; i++) {
        xm125_format_pyfloat(t[i].v, b, sizeof b);
        check_str(b, t[i].s, "pyfloat");
    }
}

/* ---- versions [A] version_parsing.py docstring, test_exploration_protocol.py factory table ---- */
static void test_versions(void)
{
    struct xm125_version v;
    CHECK(xm125_parse_version("a121-v1.2.3", &v) == 0 && v.major == 1 && v.minor == 2 && v.micro == 3 && !v.pre && !v.dev,
          "1.2.3");
    CHECK(xm125_parse_version("a111-v2.10.3-rc4", &v) == 0 && v.micro == 3 && v.pre && v.pre_number == 4 && !v.dev, "2.10.3rc4");
    CHECK(xm125_parse_version("a121-v1.2.3-123-g0e03503be1", &v) == 0 && v.micro == 4 && v.dev && v.dev_number == 123 && v.local,
          "1.2.4.dev123+g0e03503be1");
    CHECK(xm125_parse_version("a121-v1.2.3-rc4-123-g0e03503be1", &v) == 0 && v.micro == 3 && v.pre && v.pre_number == 5 &&
              v.dev && v.dev_number == 123,
          "1.2.3rc5.dev123");
    CHECK(xm125_parse_version("a2-v0.13.0-343-g9898d5df2b", &v) == 0 && strcmp(v.release_line, "a2") == 0 && v.micro == 1 &&
              v.dev_number == 343,
          "a2 0.13.1.dev343");
    CHECK(xm125_parse_version("v2.9.0", &v) != 0, "no release line");
    static const struct {
        const char *s;
        enum xm125_protocol p;
    } f[] = {
        /* Acconeer: NoCalibrationReuse, No_5_2MHz, No_15_6MHz -> not supported by this client */
        { "a121-v0.4.1", XM125_PROTO_TOO_OLD },
        { "a121-v0.4.2-279-gebaf6243f0", XM125_PROTO_TOO_OLD },
        { "a121-v0.4.2-280-ge201249eb0", XM125_PROTO_TOO_OLD },
        { "a121-v0.4.2-309-ge39f6c5857", XM125_PROTO_TOO_OLD },
        { "a121-v0.4.2-310-g3a75155701", XM125_PROTO_TOO_OLD },
        { "a121-v0.5.0", XM125_PROTO_TOO_OLD },
        { "a121-v0.6.0", XM125_PROTO_TOO_OLD },
        { "a121-v0.7.0", XM125_PROTO_TOO_OLD },
        { "a121-v0.7.0-36-ge6dee0180c", XM125_PROTO_TOO_OLD },
        /* Acconeer: ExplorationProtocol_No_IQ_Imb_Comp */
        { "a121-v0.7.0-37-gce2d06dd2e", XM125_PROTO_NO_IQ_IMB_COMP },
        /* Acconeer: ExplorationProtocol (latest) */
        { "a121-v1.9.0-84-g605f449bc9", XM125_PROTO_LATEST },
        /* [D] around the thresholds */
        { "a121-v1.9.0", XM125_PROTO_NO_IQ_IMB_COMP },
        { "a121-v1.9.0-83-gabc", XM125_PROTO_NO_IQ_IMB_COMP },
        { "a121-v1.9.1", XM125_PROTO_LATEST },
        { "a121-v1.9.1-rc1", XM125_PROTO_LATEST },
        { "a121-v1.12.0", XM125_PROTO_LATEST },
        { "a111-v2.0.0", XM125_PROTO_TOO_OLD },
    };
    for (size_t i = 0; i < sizeof f / sizeof f[0]; i++) {
        CHECK(xm125_parse_version(f[i].s, &v) == 0, "parse %s", f[i].s);
        CHECK(xm125_protocol_for(&v) == f[i].p, "protocol for %s: got %d want %d", f[i].s, xm125_protocol_for(&v), f[i].p);
    }
}

/* ---- ticks [A] unwrap_ticks.py docstring ---- */
static void test_ticks(void)
{
    uint64_t t[2] = { 10, 90 }, mn = 70;
    bool have = true;
    xm125_unwrap_ticks(t, 2, 100, &have, &mn);
    CHECK(t[0] == 110 && t[1] == 90, "unwrap([10,90], 70): %llu %llu", (unsigned long long)t[0], (unsigned long long)t[1]);
    uint64_t u[2] = { 10, 90 };
    mn = 195;
    xm125_unwrap_ticks(u, 2, 100, &have, &mn);
    CHECK(u[0] == 310 && u[1] == 290 && mn == 310, "unwrap([10,90], 195): %llu %llu min %llu", (unsigned long long)u[0],
          (unsigned long long)u[1], (unsigned long long)mn);
    /* [D] a 32-bit wrap seen one tick at a time, as the client does */
    have = false;
    uint64_t seq[] = { 4294967000ULL, 4294967290ULL, 5, 300 }, want[] = { 4294967000ULL, 4294967290ULL, 4294967301ULL, 4294967596ULL };
    for (int i = 0; i < 4; i++) {
        uint64_t x = seq[i];
        xm125_unwrap_ticks(&x, 1, 1ULL << 32, &have, &mn);
        CHECK(x == want[i], "32-bit unwrap step %d: %llu", i, (unsigned long long)x);
    }
    uint64_t bad = 100;
    CHECK(xm125_unwrap_ticks(&bad, 1, 100, &have, &mn) == XM125_EINVAL, "out of bounds");
}

/* ---- responses [A] test_responses.py VALID_SERVER_RESPONSES, test_result_message.py ----
 * Written as Python's json.dumps writes them by default (", " and ": "). */
static void test_responses(void)
{
    struct xm125_msg m;
    const char *sensor_info = "{\"status\": \"ok\", \"payload_size\": 0, \"sensor_info\": [{\"connected\": true}, {\"connected\": false}, "
                              "{\"connected\": true}, {\"connected\": false}, {\"connected\": false}]}";
    CHECK(xm125_parse_header(sensor_info, strlen(sensor_info), &m) == 0 && m.kind == XM125_MSG_SENSOR_INFO &&
              m.num_sensors == 5 && m.connected_mask == 0x5,
          "SensorInfoResponse");
    const char *baud = "{\"status\": \"ok\", \"payload_size\": 0, \"message\": \"set baudrate\"}";
    CHECK(xm125_parse_header(baud, strlen(baud), &m) == 0 && m.kind == XM125_MSG_SET_BAUDRATE, "SetBaudrateResponse");
    const char *setup = "{\"status\": \"ok\", \"tick_period\": 50, \"payload_size\": 0, \"metadata\": [[{\"sweep_data_length\": 100, "
                        "\"frame_data_length\": 100, \"subsweep_data_offset\": [0], \"subsweep_data_length\": [100], "
                        "\"calibration_temperature\": 10, \"base_step_length_m\": 0.0025, \"max_sweep_rate\": 1000.0, "
                        "\"high_speed_mode\": true}]]}";
    CHECK(xm125_parse_header(setup, strlen(setup), &m) == 0 && m.kind == XM125_MSG_SETUP && m.metadata.tick_period == 50 &&
              m.metadata.frame_data_length == 100 && m.metadata.sweep_data_length == 100 && m.metadata.num_subsweeps == 1 &&
              m.metadata.subsweep_data_length[0] == 100 && m.metadata.calibration_temperature == 10 &&
              m.metadata.base_step_length_m == 0.0025 && m.metadata.max_sweep_rate == 1000.0 && m.metadata.high_speed_mode == 1,
          "SetupResponse");
    const char *start = "{\"status\": \"start\", \"payload_size\": 0, \"message\": \"Start streaming.\"}";
    CHECK(xm125_parse_header(start, strlen(start), &m) == 0 && m.kind == XM125_MSG_START, "StartStreamingResponse");
    const char *stop = "{\"status\": \"stop\", \"payload_size\": 0, \"message\": \"Stop streaming.\"}";
    CHECK(xm125_parse_header(stop, strlen(stop), &m) == 0 && m.kind == XM125_MSG_STOP, "StopStreamingResponse");
    const char *sys = "{\"status\": \"ok\", \"system_info\": {\"rss_version\": \"v2.9.0\", \"sensor\": \"sensor_version\", "
                      "\"sensor_count\": 5, \"ticks_per_second\": 1000000, \"hw\": \"linux\"}}";
    CHECK(xm125_parse_header(sys, strlen(sys), &m) == 0 && m.kind == XM125_MSG_SYSTEM_INFO && !m.has_payload_size &&
              strcmp(m.system_info.rss_version, "v2.9.0") == 0 && m.system_info.sensor_count == 5 &&
              m.system_info.ticks_per_second == 1000000 && strcmp(m.system_info.hw, "linux") == 0 &&
              m.system_info.max_baudrate == 0,
          "SystemInfoResponse");
    const char *res = "{\"status\": \"ok\", \"result_info\": [[{\"tick\": 0, \"data_saturated\": false, \"temperature\": 0, "
                      "\"frame_delayed\": false, \"calibration_needed\": false}]], \"payload_size\": 4}";
    CHECK(xm125_parse_header(res, strlen(res), &m) == 0 && m.kind == XM125_MSG_RESULT && m.payload_size == 4 &&
              m.result.tick == 0 && m.num_results == 1,
          "ResultMessage");
    /* "response without its fields does not parse": {"status": "ok"} is none of them */
    const char *bare = "{\"status\": \"ok\"}";
    CHECK(xm125_parse_header(bare, strlen(bare), &m) == 0 && m.kind == XM125_MSG_UNKNOWN, "bare ok is unknown");
    const char *empty = "{\"payload_size\": 0, \"result_info\": []}";
    CHECK(xm125_parse_header(empty, strlen(empty), &m) == 0 && m.kind == XM125_MSG_EMPTY_RESULT, "EmptyResultMessage");
    const char *err = "{\"status\": \"error\", \"message\": \"bad config\"}";
    CHECK(xm125_parse_header(err, strlen(err), &m) == 0 && m.kind == XM125_MSG_ERROR && strcmp(m.text, "bad config") == 0, "error");
    const char *log = "{\"status\": \"log\", \"level\": \"ERROR\", \"timestamp\": 5, \"module\": \"rss\", \"log\": \"x\\\"y\"}";
    CHECK(xm125_parse_header(log, strlen(log), &m) == 0 && m.kind == XM125_MSG_LOG && strcmp(m.text, "ERROR rss: x\"y") == 0,
          "log %s", m.text);
    const char *broken = "{\"status\": \"ok\", ";
    CHECK(xm125_parse_header(broken, strlen(broken), &m) == XM125_EPROTO, "broken JSON");
    const char *badres = "{\"status\": \"ok\", \"result_info\": [[{\"tick\": 1}]], \"payload_size\": 4}";
    CHECK(xm125_parse_header(badres, strlen(badres), &m) == XM125_EPROTO, "result without fields");
}

/* ---- validation [D] sensor_config.py / subsweep_config.py rules ---- */
static void test_validation(void)
{
    struct xm125_sensor_config c;
    char why[160];
    xm125_sensor_config_default(&c);
    CHECK(xm125_sensor_config_validate(&c, why, sizeof why) == 0, "defaults valid: %s", why);
#define BAD(mut, what)                                                                                                 \
    do {                                                                                                               \
        xm125_sensor_config_default(&c);                                                                               \
        mut;                                                                                                           \
        CHECK(xm125_sensor_config_validate(&c, why, sizeof why) == XM125_EINVAL, "%s accepted", what);                 \
    } while (0)
    BAD(c.subsweeps[0].hwaas = 0, "hwaas 0");
    BAD(c.subsweeps[0].hwaas = 512, "hwaas 512");
    BAD(c.subsweeps[0].receiver_gain = 24, "gain 24");
    BAD((c.subsweeps[0].profile = 2, c.subsweeps[0].enable_loopback = true), "loopback with profile 2");
    BAD(c.subsweeps[0].prf = XM125_PRF_19_5_MHZ, "19.5 MHz with profile 3");
    BAD((c.subsweeps[0].start_point = 2000, c.subsweeps[0].num_points = 100), "end beyond 5.1 m at 15.6 MHz");
    BAD(c.subsweeps[0].start_point = -276, "start -276");
    BAD(c.sweeps_per_frame = 26, "26 x 160 = 4160 > 4095 points");
    BAD((c.double_buffering = true, c.sweeps_per_frame = 13), "13 x 160 > 2047 with double buffering");
    BAD((c.inter_frame_idle_state = XM125_IDLE_READY, c.inter_sweep_idle_state = XM125_IDLE_DEEP_SLEEP), "idle order");
    BAD((c.sweep_rate_hz = 1000, c.sweeps_per_frame = 16, c.frame_rate_hz = 70), "frame rate above sweep rate / spf");
    BAD((c.continuous_sweep_mode = true, c.sweep_rate_hz = 100, c.frame_rate_hz = 10), "continuous with frame rate");
    BAD(c.num_subsweeps = 5, "5 subsweeps");
    xm125_sensor_config_default(&c);
    c.sweeps_per_frame = 25; /* 4000 <= 4095 */
    CHECK(xm125_sensor_config_validate(&c, why, sizeof why) == 0, "4000 points valid: %s", why);
}

static void test_crc(void)
{
    CHECK(xm125_crc32(0, "123456789", 9) == 0xCBF43926u, "CRC-32 check value");
    uint32_t a = xm125_crc32(0, "1234", 4);
    CHECK(xm125_crc32(a, "56789", 5) == 0xCBF43926u, "CRC-32 incremental");
}

/* ---- in-memory transport: scripted server bytes, delivered in small chunks ---- */
struct mem {
    const uint8_t *in;
    size_t len, pos;
    char out[8192];
    size_t outlen;
    uint32_t baud;
    unsigned seed;
};

static long mem_read(void *ctx, void *buf, size_t n, int timeout_ms)
{
    (void)timeout_ms;
    struct mem *m = ctx;
    if (m->pos >= m->len)
        return 0; /* timeout */
    m->seed = m->seed * 1103515245u + 12345u;
    size_t k = 1 + (m->seed >> 16) % 7; /* 1..7 bytes per read: headers and payloads split anywhere */
    if (k > n)
        k = n;
    if (k > m->len - m->pos)
        k = m->len - m->pos;
    memcpy(buf, m->in + m->pos, k);
    m->pos += k;
    return (long)k;
}

static int mem_write(void *ctx, const void *buf, size_t n)
{
    struct mem *m = ctx;
    if (m->outlen + n < sizeof m->out) {
        memcpy(m->out + m->outlen, buf, n);
        m->outlen += n;
    }
    return 0;
}

static int mem_baud(void *ctx, uint32_t b)
{
    ((struct mem *)ctx)->baud = b;
    return 0;
}

static void mem_io(struct mem *m, struct xm125_io *io, const void *script, size_t len)
{
    memset(m, 0, sizeof *m);
    m->in = script;
    m->len = len;
    m->seed = 7;
    memset(io, 0, sizeof *io);
    io->ctx = m;
    io->read = mem_read;
    io->write = mem_write;
    io->set_baud = mem_baud;
}

#define SYS(ver, maxb) "{\"status\":\"ok\",\"system_info\":{\"rss_version\":\"" ver "\",\"sensor\":\"a121\",\"sensor_count\":1,\"ticks_per_second\":1000000,\"hw\":\"xm125\"" maxb "}}\n"
#define SENS "{\"status\":\"ok\",\"payload_size\":0,\"sensor_info\":[{\"connected\":true}]}\n"
#define BAUD "{\"status\":\"ok\",\"payload_size\":0,\"message\":\"set baudrate\"}\n"
#define SETUP2 "{\"status\":\"ok\",\"tick_period\":50,\"payload_size\":0,\"metadata\":[[{\"sweep_data_length\":1,\"frame_data_length\":1,\"subsweep_data_offset\":[0],\"subsweep_data_length\":[1],\"calibration_temperature\":10,\"base_step_length_m\":0.0025,\"max_sweep_rate\":1000.0}]]}\n"
#define START "{\"status\":\"start\",\"payload_size\":0,\"message\":\"Start streaming.\"}\n"
#define STOP "{\"status\":\"stop\",\"payload_size\":0,\"message\":\"Stop streaming.\"}\n"
#define LOG "{\"status\":\"log\",\"level\":\"INFO\",\"timestamp\":1,\"module\":\"m\",\"log\":\"hello\"}\n"
#define RES(tick) "{\"status\":\"ok\",\"result_info\":[[{\"tick\":" #tick ",\"data_saturated\":false,\"temperature\":0,\"frame_delayed\":false,\"calibration_needed\":false}]],\"payload_size\":4}\n"

static struct xm125_sensor_config one_point(void)
{
    struct xm125_sensor_config c;
    xm125_sensor_config_default(&c);
    c.subsweeps[0].num_points = 1;
    return c;
}

static void test_client_scripted(void)
{
    /* [A] the result fixture's payload bytes [0, 0, 1, 1]: real 0, imag 0x0101 */
    static const char script[] = SYS("a121-v1.9.0-84-g605f449bc9", ",\"max_baudrate\":2000000") SENS BAUD SETUP2 START LOG
        RES(4294967290) "\x00\x00\x01\x01" RES(5) "\x02\x00\xfe\xff" RES(9) "\x00\x00\x00\x00" STOP;
    struct mem m;
    struct xm125_io io;
    mem_io(&m, &io, script, sizeof script - 1);
    struct xm125_client c;
    int r = xm125_open(&c, &io, 921600, 1000);
    CHECK(r == 0, "open: %s", xm125_error(&c));
    CHECK(c.proto == XM125_PROTO_LATEST && m.baud == 921600 && c.baud == 921600, "baud switched to 921600");
    struct xm125_sensor_config cfg = one_point();
    r = xm125_setup(&c, 1, &cfg, -1, 1000);
    CHECK(r == 0, "setup: %s", xm125_error(&c));
    CHECK(xm125_start(&c, 1000) == 0, "start: %s", xm125_error(&c));
    struct xm125_frame f;
    CHECK(xm125_next(&c, &f, 1000) == 0 && f.num_complex == 1 && f.iq[0] == 0 && f.iq[1] == 257, "frame 0 = (0, 257)");
    CHECK(f.tick_unwrapped == 4294967290ULL, "tick 0");
    CHECK(xm125_next(&c, &f, 1000) == 0 && f.iq[0] == 2 && f.iq[1] == -2, "frame 1 = (2, -2)");
    CHECK(f.tick_unwrapped == 4294967301ULL && f.seq == 1, "tick 1 unwrapped across 2^32: %llu", (unsigned long long)f.tick_unwrapped);
    CHECK(c.stats.log_messages == 1, "log kept");
    /* The third result is still in flight when stop is sent: it is passed over. */
    CHECK(xm125_stop(&c, 1000) == 0, "stop: %s", xm125_error(&c));
    CHECK(c.stats.frames == 2, "two frames");
    /* What the client sent, byte for byte [A]+[D]. */
    char want[4096];
    char setup[2048];
    xm125_cmd_setup(setup, sizeof setup, XM125_PROTO_LATEST, 1, &cfg, -1);
    snprintf(want, sizeof want, "{\"cmd\":\"get_system_info\"}\n{\"cmd\":\"get_sensor_info\"}\n{\"cmd\":\"set_uart_baudrate\",\"baudrate\":921600}\n%s{\"cmd\":\"start_streaming\"}\n{\"cmd\":\"stop_streaming\"}\n", setup);
    m.out[m.outlen] = 0;
    check_str(m.out, want, "client byte stream");
    xm125_close(&c);
}

static void expect_open_fails(const char *script, uint32_t baud, int code, const char *what)
{
    struct mem m;
    struct xm125_io io;
    mem_io(&m, &io, script, strlen(script));
    struct xm125_client c;
    int r = xm125_open(&c, &io, baud, 200);
    CHECK(r == code, "%s: got %d (%s), want %d", what, r, xm125_error(&c), code);
    xm125_close(&c);
}

static void test_client_errors(void)
{
    expect_open_fails(SYS("a121-v0.7.0", ",\"max_baudrate\":2000000") SENS, 921600, XM125_ENOSYS, "old RSS refused");
    expect_open_fails("{\"status\":\"ok\",\"system_info\":{\"rss_version\":\"a121-v1.9.1\",\"sensor\":\"a111\",\"sensor_count\":1,\"ticks_per_second\":1000000}}\n",
                      921600, XM125_ENOSYS, "wrong sensor");
    expect_open_fails(SYS("a121-v1.9.1", ",\"max_baudrate\":460800") SENS, 921600, XM125_EINVAL, "above max_baudrate");
    expect_open_fails(SYS("a121-v1.9.1", "") SENS, 921600, XM125_ENOSYS, "no max_baudrate");
    expect_open_fails(SYS("a121-v1.9.1", "") "{\"status\":\"ok\",\"payload_size\":0,\"sensor_info\":[{\"connected\":false}]}\n", 115200,
                      XM125_EIO, "no sensor connected");
    expect_open_fails(SYS("a121-v1.9.1", ",\"max_baudrate\":2000000") SENS, 57600, XM125_EINVAL, "below 115200");
    expect_open_fails("", 115200, XM125_ETIMEDOUT, "silence");
    expect_open_fails("{\"status\":\"log\",\"level\":\"ERROR\",\"timestamp\":1,\"module\":\"rss\",\"log\":\"sensor fault\"}\n{\"status\":\"error\",\"message\":\"failed\"}\n",
                      115200, XM125_ESERVER, "server error");
    expect_open_fails("not json\n", 115200, XM125_EPROTO, "garbage");
    {
        struct mem m;
        struct xm125_io io;
        static const char s[] = "{\"status\":\"log\",\"level\":\"ERROR\",\"timestamp\":1,\"module\":\"rss\",\"log\":\"sensor fault\"}\n{\"status\":\"error\",\"message\":\"failed\"}\n";
        mem_io(&m, &io, s, sizeof s - 1);
        struct xm125_client c;
        xm125_open(&c, &io, 115200, 200);
        CHECK(strstr(xm125_error(&c), "failed") && strstr(xm125_error(&c), "sensor fault"), "error text carries the ERROR log: %s",
              xm125_error(&c));
        xm125_close(&c);
    }
    /* metadata that disagrees with the configuration */
    {
        static const char s[] = SYS("a121-v1.9.1", "") SENS SETUP2;
        struct mem m;
        struct xm125_io io;
        mem_io(&m, &io, s, sizeof s - 1);
        struct xm125_client c;
        CHECK(xm125_open(&c, &io, 115200, 200) == 0, "open");
        struct xm125_sensor_config cfg;
        xm125_sensor_config_default(&cfg); /* 160 points, server says 1 */
        CHECK(xm125_setup(&c, 1, &cfg, -1, 200) == XM125_EPROTO, "metadata mismatch: %s", xm125_error(&c));
        xm125_close(&c);
    }
    /* a result whose payload is not the frame size */
    {
        static const char s[] = SYS("a121-v1.9.1", "") SENS SETUP2 START "{\"status\":\"ok\",\"result_info\":[[{\"tick\":1,\"data_saturated\":false,\"temperature\":0,\"frame_delayed\":false,\"calibration_needed\":false}]],\"payload_size\":8}\n12345678";
        struct mem m;
        struct xm125_io io;
        mem_io(&m, &io, s, sizeof s - 1);
        struct xm125_client c;
        struct xm125_sensor_config cfg = one_point();
        xm125_open(&c, &io, 115200, 200);
        xm125_setup(&c, 1, &cfg, -1, 200);
        xm125_start(&c, 200);
        struct xm125_frame f;
        CHECK(xm125_next(&c, &f, 200) == XM125_EPROTO, "payload size mismatch: %s", xm125_error(&c));
        xm125_close(&c);
    }
}

/* ---- client against the emulator over a socket pair (separate processes) ---- */
static struct xm125_sensor_config breathing(void)
{
    /* The shape of Vigil's breathing session: profile 3, HWAAS 32, 0.3 m start, 24-point step, 21 points,
     * 16 sweeps per frame at 1000 Hz, 20 frames per second. */
    struct xm125_sensor_config c;
    xm125_sensor_config_default(&c);
    struct xm125_subsweep *s = &c.subsweeps[0];
    s->start_point = 120;
    s->num_points = 21;
    s->step_length = 24;
    s->profile = 3;
    s->hwaas = 32;
    c.sweeps_per_frame = 16;
    c.sweep_rate_hz = 1000;
    c.frame_rate_hz = 20;
    return c;
}

struct fdio {
    int fd;
    uint32_t baud;
};
static long fdio_read(void *ctx, void *b, size_t n, int t) { return xm125_fd_read(((struct fdio *)ctx)->fd, b, n, t); }
static int fdio_write(void *ctx, const void *b, size_t n) { return xm125_fd_write_all(((struct fdio *)ctx)->fd, b, n); }
static int fdio_baud(void *ctx, uint32_t b)
{
    ((struct fdio *)ctx)->baud = b;
    return 0;
}

static void run_e2e(const char *what, const struct xm125_emu_opts *o, uint32_t want_baud, unsigned frames, int expect_rc,
                    double *seconds)
{
    int sv[2], pipefd[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, sv) < 0 || pipe(pipefd) < 0) {
        CHECK(0, "socketpair");
        return;
    }
    pid_t pid = fork();
    if (pid == 0) {
        close(sv[0]);
        close(pipefd[0]);
        struct xm125_emu_stats st;
        int rc = xm125_emu_serve(sv[1], o, &st, NULL, NULL);
        if (write(pipefd[1], &st, sizeof st) != (ssize_t)sizeof st)
            _exit(3);
        _exit(rc == 0 ? 0 : 1);
    }
    close(sv[1]);
    close(pipefd[1]);
    struct fdio f = { sv[0], 115200 };
    struct xm125_io io = { &f, fdio_read, fdio_write, fdio_baud, NULL, NULL };
    struct xm125_client c;
    struct xm125_sensor_config cfg = breathing();
    struct timespec t0, t1;
    clock_gettime(CLOCK_MONOTONIC, &t0);
    int r = xm125_open(&c, &io, want_baud, 3000);
    if (r == 0)
        r = xm125_setup(&c, 1, &cfg, -1, 3000);
    if (r == 0)
        r = xm125_start(&c, 3000);
    uint64_t last_tick = 0;
    bool ticks_ok = true;
    for (unsigned i = 0; r == 0 && i < frames; i++) {
        struct xm125_frame fr;
        r = xm125_next(&c, &fr, 3000);
        if (r == 0 && i > 0 && fr.tick_unwrapped <= last_tick)
            ticks_ok = false;
        if (r == 0)
            last_tick = fr.tick_unwrapped;
    }
    if (r == 0)
        r = xm125_stop(&c, 3000);
    clock_gettime(CLOCK_MONOTONIC, &t1);
    if (seconds)
        *seconds = (double)(t1.tv_sec - t0.tv_sec) + (t1.tv_nsec - t0.tv_nsec) / 1e9;
    CHECK(r == expect_rc, "%s: client %d (%s)", what, r, xm125_error(&c));
    struct xm125_emu_stats st;
    memset(&st, 0, sizeof st);
    shutdown(sv[0], SHUT_RDWR);
    ssize_t got = read(pipefd[0], &st, sizeof st);
    int status = 0;
    waitpid(pid, &status, 0);
    if (expect_rc == 0) {
        CHECK(got == (ssize_t)sizeof st, "%s: emulator stats", what);
        CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0, "%s: emulator exit", what);
        CHECK(st.frames == frames && c.stats.frames == frames, "%s: frames emu %llu client %llu", what,
              (unsigned long long)st.frames, (unsigned long long)c.stats.frames);
        CHECK(st.crc32 == c.stats.crc32 && st.payload_bytes == c.stats.payload_bytes,
              "%s: payload CRC emu %08x client %08x", what, st.crc32, c.stats.crc32);
        CHECK(st.errors == 0, "%s: emulator errors %llu (%s)", what, (unsigned long long)st.errors, st.last_error);
        CHECK(ticks_ok, "%s: unwrapped ticks increase across the 2^32 wrap", what);
        CHECK(f.baud == (want_baud ? want_baud : o->max_baudrate) && st.baud == f.baud, "%s: baud %u emu %u", what, f.baud, st.baud);
        /* The pattern is reproducible: regenerate what the emulator sent and compare CRCs. */
        uint32_t crc = 0;
        int16_t *buf = calloc(xm125_frame_points(&cfg), 4);
        for (unsigned i = 0; i < frames; i++) {
            xm125_emu_pattern(o, &cfg, i, buf);
            crc = xm125_crc32(crc, buf, (size_t)xm125_frame_points(&cfg) * 4);
        }
        free(buf);
        CHECK(crc == c.stats.crc32, "%s: regenerated pattern CRC %08x client %08x", what, crc, c.stats.crc32);
    }
    xm125_close(&c);
    close(sv[0]);
    close(pipefd[0]);
}

static void test_e2e(void)
{
    struct xm125_emu_opts o;
    xm125_emu_defaults(&o);
    o.ticks_per_second = 1000000;
    o.tick0 = 4294967295u - 100000; /* wraps 0.1 s in */
    double secs = 0;
    run_e2e("latest, 40 frames at 20 Hz", &o, 921600, 40, 0, &secs);
    CHECK(secs > 1.8 && secs < 4.0, "40 frames at 20 Hz took %.2f s", secs);
    xm125_emu_defaults(&o);
    o.rss_version = "a121-v0.7.0-37-gce2d06dd2e";
    o.iq_imb_key = false;
    run_e2e("no-iq-imb-comp server", &o, 0, 10, 0, NULL);
    /* Pacing at 921600 baud, 8N1: 16 x 21 x 4 = 1344 B payload + ~150 B header per frame,
     * about 33 % of the line at 20 Hz: 20 frames still take ~1 s. */
    xm125_emu_defaults(&o);
    o.line_baud = 115200;
    o.line_follows_baud = true;
    run_e2e("paced line 921600", &o, 921600, 20, 0, &secs);
    CHECK(secs > 0.9 && secs < 3.0, "paced: %.2f s", secs);
    /* A server that expects the old key set rejects the latest command: the client reports it. */
    xm125_emu_defaults(&o);
    o.iq_imb_key = false; /* version still says latest */
    run_e2e("key-set mismatch is caught", &o, 921600, 1, XM125_ESERVER, NULL);
}

int main(void)
{
    signal(SIGPIPE, SIG_IGN);
    test_commands();
    test_setup_command();
    test_pyfloat();
    test_versions();
    test_ticks();
    test_responses();
    test_validation();
    test_crc();
    test_client_scripted();
    test_client_errors();
    test_e2e();
    printf("test_xm125: %d checks, %d failures\n", checks, failures);
    return failures ? 1 : 0;
}
