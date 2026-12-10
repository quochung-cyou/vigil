/* SPDX-License-Identifier: Apache-2.0
 * uart-check: check a serial port end to end through a loopback (a TX-RX jumper on
 * the board, or an echo at the far end), and measure the rate the line really runs at.
 *
 *   uart-check -d /dev/ser2 -b 921600 [--flow] [--seconds S | --bytes N] [--tolerance 0.03]
 *              [--timeout-ms T] [--no-rate]
 *
 * A writer thread sends a pseudo-random byte sequence; the reader checks every byte in
 * order. The line rate is bytes x 10 bits (8N1) / time from the first write to the last
 * byte read. On a real UART it cannot exceed the baud rate, so:
 *   ratio = measured / configured
 *   ratio > 1.5          the line has no real timing (an emulated UART, a pty): reported,
 *                        not judged
 *   |ratio - 1| <= tol   PASS: the UART clock the driver was told (-c) matches the silicon
 *   otherwise            FAIL: wrong input clock (-c), or a driver that cannot keep the
 *                        FIFO fed at this rate
 * --no-rate reports the rate without judging it (an emulator whose guest runs far below
 * real speed). --timeout-ms replaces the default of 2 s + 3 x the line time.
 * The last line is
 *   UART-CHECK status=PASS|FAIL dev=... baud=... bytes=... mismatches=... measured_baud=...
 *     ratio=... timing=physical|not-physical [reason="..."]
 */
#include "xm125_serial.h"

#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

struct run {
    int fd;
    size_t n, chunk;
    uint32_t seed;
    int timeout_ms;
    /* results */
    size_t got, mismatches, first_bad;
    double t_first_write, t_last_read;
    int write_err;
};

static double mono_s(void)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec / 1e9;
}

static uint8_t next_byte(uint32_t *s)
{
    uint32_t x = *s;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *s = x;
    return (uint8_t)(x >> 11);
}

static void *writer(void *arg)
{
    struct run *r = arg;
    uint32_t s = r->seed;
    uint8_t *buf = malloc(r->chunk);
    size_t sent = 0;
    r->t_first_write = mono_s();
    while (sent < r->n) {
        size_t k = r->n - sent < r->chunk ? r->n - sent : r->chunk;
        for (size_t i = 0; i < k; i++)
            buf[i] = next_byte(&s);
        if (xm125_fd_write_all(r->fd, buf, k) < 0) {
            r->write_err = 1;
            break;
        }
        sent += k;
    }
    free(buf);
    return NULL;
}

int main(int argc, char **argv)
{
    const char *dev = NULL;
    uint32_t baud = 115200;
    bool flow = false;
    double seconds = 2.0, tol = 0.03;
    long bytes = 0, timeout_ms = 0;
    bool judge_rate = true;
    size_t chunk = 256;
    for (int i = 1; i < argc; i++) {
        const char *a = argv[i];
        if (!strcmp(a, "-d") && i + 1 < argc)
            dev = argv[++i];
        else if (!strcmp(a, "-b") && i + 1 < argc)
            baud = (uint32_t)strtoul(argv[++i], NULL, 0);
        else if (!strcmp(a, "--flow"))
            flow = true;
        else if (!strcmp(a, "--seconds") && i + 1 < argc)
            seconds = atof(argv[++i]);
        else if (!strcmp(a, "--tolerance") && i + 1 < argc)
            tol = atof(argv[++i]);
        else if (!strcmp(a, "--bytes") && i + 1 < argc)
            bytes = strtol(argv[++i], NULL, 0);
        else if (!strcmp(a, "--timeout-ms") && i + 1 < argc)
            timeout_ms = strtol(argv[++i], NULL, 0);
        else if (!strcmp(a, "--no-rate"))
            judge_rate = false;
        else if (!strcmp(a, "--chunk") && i + 1 < argc)
            chunk = (size_t)strtoul(argv[++i], NULL, 0);
        else {
            fprintf(stderr, "usage: uart-check -d DEV [-b BAUD] [--flow] [--seconds S | --bytes N] [--tolerance T] [--timeout-ms T] [--no-rate] [--chunk N]\n");
            return 2;
        }
    }
    if (!dev || baud == 0 || chunk == 0) {
        fprintf(stderr, "uart-check: -d DEV required\n");
        return 2;
    }
    char err[200];
    struct xm125_serial s;
    if (xm125_serial_open(&s, dev, baud, flow, err, sizeof err) != 0) {
        printf("UART-CHECK status=FAIL dev=%s baud=%u reason=\"%s\"\n", dev, (unsigned)baud, err);
        return 1;
    }
    tcflush(s.fd, TCIOFLUSH);
    struct run r;
    memset(&r, 0, sizeof r);
    r.fd = s.fd;
    r.n = bytes > 0 ? (size_t)bytes : (size_t)(seconds * baud / 10.0);
    if (r.n < 64)
        r.n = 64;
    r.chunk = chunk;
    r.seed = 0x5EED1234u;
    /* allow 3x the line time plus 2 s before declaring bytes lost */
    r.timeout_ms = timeout_ms > 0 ? (int)timeout_ms : 2000 + (int)(3000.0 * r.n * 10.0 / baud);
    pthread_t th;
    pthread_create(&th, NULL, writer, &r);
    uint32_t expect_seed = r.seed;
    uint8_t buf[4096];
    double deadline = mono_s() + r.timeout_ms / 1000.0;
    r.first_bad = (size_t)-1;
    while (r.got < r.n) {
        int left = (int)((deadline - mono_s()) * 1000);
        if (left <= 0)
            break;
        long k = xm125_fd_read(s.fd, buf, sizeof buf, left < 500 ? left : 500);
        if (k < 0)
            break;
        for (long i = 0; i < k && r.got < r.n; i++) {
            if (buf[i] != next_byte(&expect_seed)) {
                if (r.mismatches == 0)
                    r.first_bad = r.got;
                r.mismatches++;
            }
            r.got++;
        }
        if (k > 0)
            r.t_last_read = mono_s();
    }
    pthread_join(th, NULL);
    double el = r.got ? r.t_last_read - r.t_first_write : 0;
    double measured = el > 0 ? (double)r.got * 10.0 / el : 0;
    double ratio = measured / baud;
    bool physical = ratio <= 1.5;
    const char *reason = NULL;
    if (r.write_err)
        reason = "write failed";
    else if (r.got < r.n)
        reason = "bytes lost or no loopback (jumper TX to RX, or an echo at the far end)";
    else if (r.mismatches)
        reason = "corrupted bytes";
    else if (judge_rate && physical && (ratio < 1 - tol || ratio > 1 + tol))
        reason = "line rate differs from the baud rate: check the input clock (-c) or the driver's throughput";
    printf("UART-CHECK status=%s dev=%s baud=%u flow=%d bytes=%zu received=%zu mismatches=%zu first_bad=%lld elapsed_s=%.4f "
           "measured_baud=%.0f ratio=%.4f timing=%s",
           reason ? "FAIL" : "PASS", dev, (unsigned)baud, flow, r.n, r.got, r.mismatches,
           r.mismatches ? (long long)r.first_bad : -1LL, el, measured, ratio, !judge_rate ? "not-judged" : physical ? "physical" : "not-physical");
    if (reason)
        printf(" reason=\"%s\"", reason);
    printf("\n");
    xm125_serial_close(&s);
    return reason ? 1 : 0;
}
