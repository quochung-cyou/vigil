/* SPDX-License-Identifier: Apache-2.0
 * xm125-emu: serve the Exploration Server protocol on one end of a serial line.
 *
 *   xm125-emu --pty [--pty-path-file F]     create a pseudo-terminal; the client opens the
 *                                           path printed as "XM125-EMU PTY <path>"
 *   xm125-emu --unix PATH                   connect to a Unix socket (a QEMU -chardev socket
 *                                           server that backs the guest's serial port)
 *   xm125-emu --device PATH [--baud B]      a real serial port (e.g. a USB-UART to the board)
 *
 * Options: --rss-version S, --no-iq-imb-key, --max-baudrate B, --tps N, --tick0 N,
 *   --line-baud B (pace output at B, 8N1; follows set_uart_baudrate), --max-frames N,
 *   --target-m M, --breath-hz F, --breath-amp-m M, --amplitude A, --noise N, --seed S,
 *   --iq-file F, --keep-going (do not end at stop_streaming), --connect-timeout S, -v.
 * After every stop_streaming (with --keep-going, one per client session) and at the end
 * it prints one line, frames/bytes/CRC/delays counting from the last start_streaming:
 *   XM125-EMU-SUMMARY frames=N payload_bytes=B crc32=XXXXXXXX commands=C noise_lines=K
 *     errors=E baud=B setup=0|1 started=0|1 stopped=0|1 delayed=D
 */
#include "xm125_emu.h"
#include "xm125_fixture.h"
#include "xm125_serial.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

static int tty_set_baud(int fd, uint32_t baud, void *ud)
{
    (void)ud;
    tcdrain(fd);
    return xm125_tty_configure(fd, baud, false);
}

static void print_summary(const struct xm125_emu_stats *st, void *ud)
{
    (void)ud;
    printf("XM125-EMU-SUMMARY frames=%llu payload_bytes=%llu crc32=%08x commands=%llu noise_lines=%llu errors=%llu "
           "baud=%u setup=%d started=%d stopped=%d delayed=%llu frame_points=%u%s%s\n",
           (unsigned long long)st->frames, (unsigned long long)st->payload_bytes, (unsigned)st->crc32,
           (unsigned long long)st->commands, (unsigned long long)st->noise_lines, (unsigned long long)st->errors,
           (unsigned)st->baud, st->setup_ok, st->started, st->stopped, (unsigned long long)st->delayed,
           (unsigned)st->frame_points, st->errors ? " last_error=" : "", st->errors ? st->last_error : "");
    fflush(stdout);
}

static void usage(void)
{
    fprintf(stderr, "usage: xm125-emu (--pty [--pty-path-file F] | --unix PATH | --device PATH [--baud B]) [options]\n");
    exit(2);
}

int main(int argc, char **argv)
{
    struct xm125_emu_opts o;
    xm125_emu_defaults(&o);
    const char *mode = NULL, *path = NULL, *pty_file = NULL;
    uint32_t dev_baud = 115200;
    double connect_timeout = 60;
    for (int i = 1; i < argc; i++) {
        const char *a = argv[i];
#define NEXT() (i + 1 < argc ? argv[++i] : (usage(), (char *)NULL))
        if (!strcmp(a, "--pty"))
            mode = "pty";
        else if (!strcmp(a, "--pty-path-file"))
            pty_file = NEXT();
        else if (!strcmp(a, "--unix")) {
            mode = "unix";
            path = NEXT();
        } else if (!strcmp(a, "--device")) {
            mode = "device";
            path = NEXT();
        } else if (!strcmp(a, "--baud"))
            dev_baud = (uint32_t)strtoul(NEXT(), NULL, 0);
        else if (!strcmp(a, "--rss-version"))
            o.rss_version = NEXT();
        else if (!strcmp(a, "--no-iq-imb-key"))
            o.iq_imb_key = false;
        else if (!strcmp(a, "--max-baudrate"))
            o.max_baudrate = (uint32_t)strtoul(NEXT(), NULL, 0);
        else if (!strcmp(a, "--tps"))
            o.ticks_per_second = (uint32_t)strtoul(NEXT(), NULL, 0);
        else if (!strcmp(a, "--tick0"))
            o.tick0 = (uint32_t)strtoul(NEXT(), NULL, 0);
        else if (!strcmp(a, "--line-baud"))
            o.line_baud = (uint32_t)strtoul(NEXT(), NULL, 0);
        else if (!strcmp(a, "--max-frames"))
            o.max_frames = strtoull(NEXT(), NULL, 0);
        else if (!strcmp(a, "--target-m"))
            o.target_m = atof(NEXT());
        else if (!strcmp(a, "--breath-hz"))
            o.breath_hz = atof(NEXT());
        else if (!strcmp(a, "--breath-amp-m"))
            o.breath_amp_m = atof(NEXT());
        else if (!strcmp(a, "--amplitude"))
            o.amplitude = atof(NEXT());
        else if (!strcmp(a, "--noise"))
            o.noise = atof(NEXT());
        else if (!strcmp(a, "--seed"))
            o.seed = (uint32_t)strtoul(NEXT(), NULL, 0);
        else if (!strcmp(a, "--iq-file"))
            o.iq_file = NEXT();
        else if (!strcmp(a, "--keep-going"))
            o.exit_on_stop = false;
        else if (!strcmp(a, "--connect-timeout"))
            connect_timeout = atof(NEXT());
        else if (!strcmp(a, "-v"))
            o.verbose++;
        else
            usage();
    }
    if (!mode)
        usage();
    int fd = -1, keep = -1;
    int (*set_baud)(int, uint32_t, void *) = NULL;
    if (!strcmp(mode, "pty")) {
        char slave[128];
        fd = xm125_open_pty(slave, sizeof slave, &keep);
        if (fd < 0) {
            perror("xm125-emu: pty");
            return 1;
        }
        printf("XM125-EMU PTY %s\n", slave);
        fflush(stdout);
        if (pty_file) {
            FILE *f = fopen(pty_file, "w");
            if (!f) {
                perror(pty_file);
                return 1;
            }
            fprintf(f, "%s\n", slave);
            fclose(f);
        }
    } else if (!strcmp(mode, "unix")) {
        fd = xm125_connect_unix(path, connect_timeout);
        if (fd < 0) {
            fprintf(stderr, "xm125-emu: cannot connect to %s: %s\n", path, strerror(errno));
            return 1;
        }
        printf("XM125-EMU CONNECTED %s\n", path);
        fflush(stdout);
    } else {
        fd = open(path, O_RDWR | O_NOCTTY);
        if (fd < 0 || xm125_tty_configure(fd, dev_baud, false) < 0) {
            fprintf(stderr, "xm125-emu: %s: %s\n", path, strerror(errno));
            return 1;
        }
        set_baud = tty_set_baud;
        printf("XM125-EMU DEVICE %s %u\n", path, (unsigned)dev_baud);
        fflush(stdout);
    }
    struct xm125_emu_stats st;
    if (!o.exit_on_stop)
        o.on_session_end = print_summary;
    int rc = xm125_emu_serve(fd, &o, &st, set_baud, NULL);
    print_summary(&st, NULL);
    /* Let the client read the last reply before the line goes away: closing a pty
     * master discards what the slave has not read yet. */
    if (set_baud)
        tcdrain(fd);
    if (keep >= 0) {
        struct timespec ts = { 1, 0 };
        nanosleep(&ts, NULL);
        close(keep);
    }
    close(fd);
    return rc == 0 ? 0 : 1;
}
