/* SPDX-License-Identifier: Apache-2.0
 * xm125-stream: connect to an XM125 (Exploration Server) on a serial device,
 * configure a sparse-IQ session, stream N frames, report what arrived.
 *
 *   xm125-stream -d /dev/ser2 [-b 921600] [-n 100] [options]
 *
 *   -d DEV            serial device (QNX: /dev/serN; Linux: /dev/ttyUSB0, a pty)
 *   -b BAUD           rate after the handshake (default 921600; 0 = the server's max_baudrate)
 *   --boot-baud B     rate the server starts at (default 115200)
 *   --no-rtscts       no hardware flow control (the Exploration Tool uses it by default)
 *   --no-break        skip the break + 1 s + flush before the first command
 *   -n N              frames to read (default 100)
 *   --timeout-ms T    per message (default 3000)
 *   --start-point P --num-points N --step L --profile 1..5 --hwaas H --gain G
 *   --prf 19.5|15.6|13.0|8.7|6.5|5.2 --spf S --sweep-rate HZ --frame-rate HZ --update-rate HZ
 *                     the session (defaults: Acconeer's SensorConfig defaults)
 *   --raw FILE        append every frame payload (int16 re, im, little-endian)
 *   -q                only the final line
 *
 * The last line is
 *   XM125-RESULT status=PASS|FAIL frames=N payload_bytes=B crc32=XXXXXXXX ... [reason="..."]
 * and the exit status is 0 only for PASS.
 */
#include "xm125.h"
#include "xm125_serial.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static void usage(void)
{
    fprintf(stderr, "usage: xm125-stream -d DEV [-b BAUD] [-n FRAMES] [options] (see the source header)\n");
    exit(2);
}

static double mono_s(void)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec / 1e9;
}

static const char *proto_name(enum xm125_protocol p)
{
    return p == XM125_PROTO_LATEST ? "latest" : p == XM125_PROTO_NO_IQ_IMB_COMP ? "no_iq_imb_comp" : "too_old";
}

static int cmp_d(const void *a, const void *b)
{
    double x = *(const double *)a, y = *(const double *)b;
    return x < y ? -1 : x > y;
}

int main(int argc, char **argv)
{
    const char *dev = NULL, *raw = NULL;
    uint32_t baud = 921600, boot = XM125_DEFAULT_BAUD;
    bool rtscts = true, brk = true, quiet = false;
    unsigned long frames = 100;
    int timeout = 3000;
    double update_rate = -1;
    struct xm125_sensor_config cfg;
    xm125_sensor_config_default(&cfg);
    struct xm125_subsweep *s = &cfg.subsweeps[0];
    for (int i = 1; i < argc; i++) {
        const char *a = argv[i];
#define NEXT() (i + 1 < argc ? argv[++i] : (usage(), (char *)NULL))
        if (!strcmp(a, "-d"))
            dev = NEXT();
        else if (!strcmp(a, "-b"))
            baud = (uint32_t)strtoul(NEXT(), NULL, 0);
        else if (!strcmp(a, "--boot-baud"))
            boot = (uint32_t)strtoul(NEXT(), NULL, 0);
        else if (!strcmp(a, "--no-rtscts"))
            rtscts = false;
        else if (!strcmp(a, "--no-break"))
            brk = false;
        else if (!strcmp(a, "-n"))
            frames = strtoul(NEXT(), NULL, 0);
        else if (!strcmp(a, "--timeout-ms"))
            timeout = atoi(NEXT());
        else if (!strcmp(a, "--start-point"))
            s->start_point = atoi(NEXT());
        else if (!strcmp(a, "--num-points"))
            s->num_points = (uint16_t)atoi(NEXT());
        else if (!strcmp(a, "--step"))
            s->step_length = (uint16_t)atoi(NEXT());
        else if (!strcmp(a, "--profile"))
            s->profile = (uint8_t)atoi(NEXT());
        else if (!strcmp(a, "--hwaas"))
            s->hwaas = (uint16_t)atoi(NEXT());
        else if (!strcmp(a, "--gain"))
            s->receiver_gain = (uint8_t)atoi(NEXT());
        else if (!strcmp(a, "--prf")) {
            static const char *names[] = { "19.5", "15.6", "13.0", "8.7", "6.5", "5.2" };
            const char *v = NEXT();
            int k = -1;
            for (int j = 0; j < 6; j++)
                if (!strcmp(v, names[j]))
                    k = j;
            if (k < 0)
                usage();
            s->prf = (enum xm125_prf)k;
        } else if (!strcmp(a, "--spf"))
            cfg.sweeps_per_frame = (uint16_t)atoi(NEXT());
        else if (!strcmp(a, "--sweep-rate"))
            cfg.sweep_rate_hz = atof(NEXT());
        else if (!strcmp(a, "--frame-rate"))
            cfg.frame_rate_hz = atof(NEXT());
        else if (!strcmp(a, "--update-rate"))
            update_rate = atof(NEXT());
        else if (!strcmp(a, "--raw"))
            raw = NEXT();
        else if (!strcmp(a, "-q"))
            quiet = true;
        else
            usage();
    }
    if (!dev)
        usage();

    char why[200] = "";
    struct xm125_serial ser;
    if (xm125_serial_open(&ser, dev, boot, rtscts, why, sizeof why) != XM125_OK) {
        printf("XM125-RESULT status=FAIL frames=0 reason=\"%s\"\n", why);
        return 1;
    }
    struct xm125_io io;
    xm125_serial_bind(&ser, &io, brk);
    struct xm125_client c;
    int r = xm125_open(&c, &io, baud, timeout);
    if (r == XM125_OK && !quiet) {
        printf("XM125 system rss_version=%s sensor=%s sensor_count=%u ticks_per_second=%u hw=%s max_baudrate=%u protocol=%s baud=%u rtscts=%d\n",
               c.sys.rss_version, c.sys.sensor, c.sys.sensor_count, (unsigned)c.sys.ticks_per_second, c.sys.hw,
               (unsigned)c.sys.max_baudrate, proto_name(c.proto), (unsigned)c.baud, rtscts);
    }
    if (r == XM125_OK)
        r = xm125_setup(&c, 1, &cfg, update_rate, timeout);
    if (r == XM125_OK && !quiet) {
        printf("XM125 metadata frame_data_length=%u sweep_data_length=%u tick_period=%u calibration_temperature=%d "
               "base_step_length_m=%g max_sweep_rate=%g link_load=%.3f\n",
               (unsigned)c.md.frame_data_length, (unsigned)c.md.sweep_data_length, (unsigned)c.md.tick_period,
               c.md.calibration_temperature, c.md.base_step_length_m, c.md.max_sweep_rate,
               xm125_link_load(&cfg, c.baud, 160.0));
        fflush(stdout);
    }
    FILE *rf = NULL;
    if (r == XM125_OK && raw && !(rf = fopen(raw, "ab"))) {
        snprintf(c.err, sizeof c.err, "cannot open %s", raw);
        r = XM125_EIO;
    }
    double *dt = calloc(frames ? frames : 1, sizeof *dt);
    double t_first = 0, t_last = 0, w_first = 0, w_prev = 0;
    uint64_t tick_first = 0, tick_last = 0;
    unsigned long got = 0;
    if (r == XM125_OK)
        r = xm125_start(&c, timeout);
    while (r == XM125_OK && got < frames) {
        struct xm125_frame f;
        r = xm125_next(&c, &f, timeout);
        if (r)
            break;
        double w = mono_s();
        if (got == 0) {
            t_first = f.time_s;
            tick_first = f.tick_unwrapped;
            w_first = w;
        } else {
            dt[got - 1] = w - w_prev;
        }
        w_prev = w;
        t_last = f.time_s;
        tick_last = f.tick_unwrapped;
        if (rf)
            fwrite(f.iq, 4, f.num_complex, rf);
        got++;
    }
    int stop_r = XM125_OK;
    if (c.streaming)
        stop_r = xm125_stop(&c, timeout);
    if (rf)
        fclose(rf);
    double p50 = 0, p99 = 0, mx = 0;
    if (got > 1) {
        size_t n = got - 1; /* intervals, sorted ascending; nearest-rank percentiles */
        qsort(dt, n, sizeof *dt, cmp_d);
        p50 = dt[(size_t)ceil(0.50 * (double)n) - 1];
        p99 = dt[(size_t)ceil(0.99 * (double)n) - 1];
        mx = dt[n - 1];
    }
    bool pass = r == XM125_OK && stop_r == XM125_OK && got == frames;
    printf("XM125-RESULT status=%s frames=%lu payload_bytes=%llu crc32=%08x first_tick=%llu last_tick=%llu "
           "server_span_s=%.6f wall_span_s=%.3f wall_dt_p50_ms=%.2f wall_dt_p99_ms=%.2f wall_dt_max_ms=%.2f "
           "delayed=%llu saturated=%llu calibration_needed=%llu logs=%llu baud=%u",
           pass ? "PASS" : "FAIL", got, (unsigned long long)c.stats.payload_bytes, (unsigned)c.stats.crc32,
           (unsigned long long)tick_first, (unsigned long long)tick_last, t_last - t_first, got ? w_prev - w_first : 0,
           p50 * 1e3, p99 * 1e3, mx * 1e3, (unsigned long long)c.stats.delayed, (unsigned long long)c.stats.saturated,
           (unsigned long long)c.stats.calibration_needed, (unsigned long long)c.stats.log_messages, (unsigned)c.baud);
    if (!pass)
        printf(" reason=\"%s\"", c.err[0] ? c.err : "stopped early");
    printf("\n");
    free(dt);
    xm125_close(&c);
    xm125_serial_close(&ser);
    return pass ? 0 : 1;
}
