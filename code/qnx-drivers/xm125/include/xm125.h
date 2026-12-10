/* SPDX-License-Identifier: Apache-2.0
 *
 * libxm125: a host-side client for an Acconeer XM125 (A121 radar) running
 * Acconeer's Exploration Server firmware, over a serial line.
 *
 * Written from Acconeer's published Exploration Tool sources (Clear BSD
 * licence, see ../SOURCES.md for the files, commit and sha256): the framing
 * (a JSON header line ending in '\n', then `payload_size` raw bytes), the
 * commands, the response kinds and the order in which they are recognised,
 * the setup command's fields, the RSS version rules that select a protocol
 * variant, and the tick unwrapping. No Acconeer code is copied; nothing here
 * needs Acconeer's RSS library.
 *
 * Portable C99 + POSIX: builds with qcc for QNX SDP 8.0 (aarch64le,
 * x86_64) and with any C compiler on Linux.
 */
#ifndef XM125_H
#define XM125_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define XM125_MAX_SUBSWEEPS 4      /* SensorConfig.MAX_NUM_SUBSWEEPS */
#define XM125_MAX_HWAAS 511        /* SubsweepConfig hwaas validator */
#define XM125_MAX_RECEIVER_GAIN 23 /* SubsweepConfig receiver_gain validator */
#define XM125_BUFFER_POINTS 4096   /* SensorConfig BUFFER_SIZE */
#define XM125_HEADER_MAX 16384     /* longest header line accepted */
#define XM125_DEFAULT_BAUD 115200  /* the link speed before set_uart_baudrate */

/* Error codes (negative returns). */
enum {
    XM125_OK = 0,
    XM125_EINVAL = -1,   /* bad argument or configuration */
    XM125_EIO = -2,      /* transport failure */
    XM125_ETIMEDOUT = -3,/* no complete message in time */
    XM125_EPROTO = -4,   /* malformed or unexpected message */
    XM125_ESERVER = -5,  /* the server answered "status":"error" */
    XM125_ENOSYS = -6,   /* server version or feature not supported by this client */
    XM125_ENOMEM = -7,
    XM125_ESPACE = -8    /* output buffer too small */
};

/* Pulse repetition frequency (config_enums.py PRF); the wire names are "19_5_MHz" etc. */
enum xm125_prf {
    XM125_PRF_19_5_MHZ = 0,
    XM125_PRF_15_6_MHZ,
    XM125_PRF_13_0_MHZ,
    XM125_PRF_8_7_MHZ,
    XM125_PRF_6_5_MHZ,
    XM125_PRF_5_2_MHZ
};

/* Idle state (config_enums.py IdleState); the wire names are "deep_sleep", "sleep", "ready". */
enum xm125_idle { XM125_IDLE_DEEP_SLEEP = 0, XM125_IDLE_SLEEP = 1, XM125_IDLE_READY = 2 };

/* Protocol variant, chosen from the server's RSS version (exploration_protocol/_factory.py).
 * Only the two newest are implemented; older servers are refused with XM125_ENOSYS. */
enum xm125_protocol {
    XM125_PROTO_LATEST = 0,       /* RSS >= 1.9.1.dev84 */
    XM125_PROTO_NO_IQ_IMB_COMP,   /* 0.7.1.dev37 <= RSS < 1.9.1.dev84: no iq_imbalance_compensation key */
    XM125_PROTO_TOO_OLD           /* older: not supported here */
};

struct xm125_subsweep {
    int32_t start_point;   /* in points of ~2.5 mm */
    uint16_t num_points;
    uint16_t step_length;
    uint8_t profile;       /* 1..5 */
    uint16_t hwaas;        /* 1..511 */
    uint8_t receiver_gain; /* 0..23 */
    bool enable_tx;
    bool enable_loopback;
    bool phase_enhancement;
    bool iq_imbalance_compensation;
    enum xm125_prf prf;
};

struct xm125_sensor_config {
    struct xm125_subsweep subsweeps[XM125_MAX_SUBSWEEPS];
    unsigned num_subsweeps;
    uint16_t sweeps_per_frame;
    double sweep_rate_hz; /* 0 = unlocked (the RSS sentinel; Python None) */
    double frame_rate_hz; /* 0 = unlocked */
    bool continuous_sweep_mode;
    bool double_buffering;
    enum xm125_idle inter_frame_idle_state;
    enum xm125_idle inter_sweep_idle_state;
};

/* Acconeer's defaults: one subsweep, start 80, 160 points, step 1, profile 3,
 * HWAAS 8, gain 16, TX on, PRF 15.6 MHz, 1 sweep per frame, rates unlocked,
 * deep sleep between frames, ready between sweeps. */
void xm125_sensor_config_default(struct xm125_sensor_config *c);
void xm125_subsweep_default(struct xm125_subsweep *s);

/* Acconeer's documented validation rules (sensor_config.py, subsweep_config.py).
 * Returns XM125_OK or XM125_EINVAL with the first reason in why. */
int xm125_sensor_config_validate(const struct xm125_sensor_config *c, char *why, size_t cap);

/* Total complex samples in one frame: sweeps_per_frame x sum(num_points). */
uint32_t xm125_frame_points(const struct xm125_sensor_config *c);

/* ---- Commands: exact bytes, each ending in '\n'. Return length or XM125_ESPACE. ---- */
int xm125_cmd_get_system_info(char *out, size_t cap);
int xm125_cmd_get_sensor_info(char *out, size_t cap);
int xm125_cmd_start_streaming(char *out, size_t cap);
int xm125_cmd_stop_streaming(char *out, size_t cap);
int xm125_cmd_set_uart_baudrate(char *out, size_t cap, uint32_t baudrate);
/* One group with one sensor. update_rate_hz < 0 leaves "update_rate" out (Python None).
 * Key order follows the Exploration Tool's to_dict() order, compact separators. */
int xm125_cmd_setup(char *out, size_t cap, enum xm125_protocol proto, unsigned sensor_id,
                    const struct xm125_sensor_config *c, double update_rate_hz);

/* ---- RSS version: "a121-vA.B.C[-rcD][-E-gF]" (version_parsing.py) ---- */
struct xm125_version {
    char release_line[8]; /* "a121" */
    unsigned major, minor, micro;
    bool pre;             /* rc */
    unsigned pre_number;
    bool dev;             /* commits after the tag, already bumped as Acconeer does */
    unsigned dev_number;
    bool local;           /* +gSHA */
};
int xm125_parse_version(const char *s, struct xm125_version *v);
/* <0, 0, >0 like strcmp, PEP 440 order restricted to these forms (local segment last). */
int xm125_version_cmp(const struct xm125_version *a, const struct xm125_version *b);
enum xm125_protocol xm125_protocol_for(const struct xm125_version *v);

/* ---- Tick unwrapping (unwrap_ticks.py, limit 2^32) ----
 * ticks[n] in place; *min_tick is the previous maximum (have_min=false at start). */
int xm125_unwrap_ticks(uint64_t *ticks, size_t n, uint64_t limit, bool *have_min, uint64_t *min_tick);

/* ---- Messages ---- */
enum xm125_msg_kind {
    XM125_MSG_EMPTY_RESULT = 0,
    XM125_MSG_SET_BAUDRATE,
    XM125_MSG_ERROR,
    XM125_MSG_LOG,
    XM125_MSG_RESULT,
    XM125_MSG_SYSTEM_INFO,
    XM125_MSG_SENSOR_INFO,
    XM125_MSG_SETUP,
    XM125_MSG_START,
    XM125_MSG_STOP,
    XM125_MSG_UNKNOWN
};
const char *xm125_msg_kind_name(enum xm125_msg_kind k);

struct xm125_system_info {
    char rss_version[64];
    char sensor[16];
    unsigned sensor_count;
    uint32_t ticks_per_second;
    char hw[32];       /* "" when absent */
    uint32_t max_baudrate; /* 0 when absent */
};

struct xm125_metadata {
    uint32_t frame_data_length;
    uint32_t sweep_data_length;
    unsigned num_subsweeps;
    uint32_t subsweep_data_offset[XM125_MAX_SUBSWEEPS];
    uint32_t subsweep_data_length[XM125_MAX_SUBSWEEPS];
    int calibration_temperature;
    double base_step_length_m;
    double max_sweep_rate;
    int high_speed_mode; /* -1 absent, 0, 1 */
    uint32_t tick_period;
};

struct xm125_result_info {
    uint32_t tick;
    bool data_saturated;
    bool frame_delayed;
    bool calibration_needed;
    int temperature;
};

struct xm125_msg {
    enum xm125_msg_kind kind;
    bool has_payload_size;
    uint32_t payload_size;
    char text[256]; /* error or log message; log: "LEVEL module: text" */
    char log_level[16];
    struct xm125_system_info system_info;    /* SYSTEM_INFO */
    unsigned num_sensors;                     /* SENSOR_INFO */
    uint32_t connected_mask;                  /* SENSOR_INFO: bit i = sensor i+1 */
    struct xm125_metadata metadata;           /* SETUP: first group, first sensor */
    unsigned num_results;                     /* RESULT: entries in the first group */
    struct xm125_result_info result;          /* RESULT: first entry */
};

/* Parse one header line (without or with its '\n'). Classifies in the order the
 * Exploration Tool tries its parsers (exploration_protocol/_latest.py). */
int xm125_parse_header(const char *line, size_t len, struct xm125_msg *m);

/* ---- Transport ---- */
struct xm125_io {
    void *ctx;
    /* Up to n bytes; >0 bytes read, 0 timeout, <0 error. timeout_ms < 0 waits forever. */
    long (*read)(void *ctx, void *buf, size_t n, int timeout_ms);
    /* All n bytes or <0. */
    int (*write)(void *ctx, const void *buf, size_t n);
    /* Change the line speed (after the server acknowledged set_uart_baudrate). May be NULL. */
    int (*set_baud)(void *ctx, uint32_t baud);
    /* Optional, as ExploreSerialLink.connect does: break, wait 1 s, flush input. */
    int (*send_break)(void *ctx);
    int (*flush_input)(void *ctx);
};

/* ---- Client session ---- */
struct xm125_frame {
    const int16_t *iq;      /* interleaved real, imag (little-endian on the wire), num_complex pairs */
    uint32_t num_complex;   /* sweeps x points */
    uint32_t sweeps;
    uint32_t points;        /* per sweep (sum over subsweeps) */
    uint64_t tick_unwrapped;
    double time_s;          /* tick_unwrapped / ticks_per_second */
    struct xm125_result_info info;
    uint64_t seq;           /* 0, 1, 2, ... */
};

struct xm125_stats {
    uint64_t frames;
    uint64_t payload_bytes;
    uint64_t header_bytes;
    uint64_t log_messages;
    uint64_t delayed;
    uint64_t saturated;
    uint64_t calibration_needed;
    uint32_t crc32;          /* CRC-32 (IEEE) over every frame payload, in order */
};

struct xm125_client {
    struct xm125_io io;
    enum xm125_protocol proto;
    struct xm125_version version;
    struct xm125_system_info sys;
    uint32_t connected_mask;
    unsigned num_sensors;
    struct xm125_metadata md;
    uint32_t baud;
    bool set_up;
    bool streaming;
    uint8_t *rbuf;
    size_t rcap, rlen, rpos;
    uint8_t *payload;
    size_t payload_cap;
    bool have_min_tick;
    uint64_t min_tick;
    struct xm125_stats stats;
    char err[320];
    char last_error_log[256];
    char last_log[256];
};

/* Handshake as the Exploration Tool does it: optional break + 1 s + flush,
 * get_system_info (sensor must be "a121"), get_sensor_info (at least one sensor
 * connected), pick the protocol from rss_version, then set_uart_baudrate when
 * want_baud != 115200 (refused if above the server's max_baudrate). */
int xm125_open(struct xm125_client *c, const struct xm125_io *io, uint32_t want_baud, int timeout_ms);
int xm125_setup(struct xm125_client *c, unsigned sensor_id, const struct xm125_sensor_config *cfg,
                double update_rate_hz, int timeout_ms);
int xm125_start(struct xm125_client *c, int timeout_ms);
/* The next frame; f->iq stays valid until the next call. */
int xm125_next(struct xm125_client *c, struct xm125_frame *f, int timeout_ms);
/* stop_streaming; result messages still in flight are discarded. */
int xm125_stop(struct xm125_client *c, int timeout_ms);
void xm125_close(struct xm125_client *c);
const char *xm125_error(const struct xm125_client *c);

/* Bytes per second the stream needs on the line: (header estimate + payload) x frame rate,
 * and the share of a baud rate with 8N1 framing (10 bits per byte). */
double xm125_link_load(const struct xm125_sensor_config *c, uint32_t baud, double header_bytes);

/* CRC-32 (IEEE 802.3, reflected, init and xorout 0xFFFFFFFF). crc = 0 to start. */
uint32_t xm125_crc32(uint32_t crc, const void *data, size_t n);

/* Python repr() of a float as json.dumps prints it ("20.0", "0.0025", "1e-05"). */
int xm125_format_pyfloat(double v, char *out, size_t cap);

#ifdef __cplusplus
}
#endif
#endif
