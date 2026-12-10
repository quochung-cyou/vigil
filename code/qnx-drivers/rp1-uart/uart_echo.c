/* SPDX-License-Identifier: Apache-2.0
 * uart-echo: the far end of a serial line for uart-check when no jumper is
 * possible: every byte that arrives is sent back.
 *
 *   uart-echo --pty [--pty-path-file F]      a pseudo-terminal (prints "UART-ECHO PTY <path>")
 *   uart-echo --unix PATH                    a Unix socket (a QEMU -chardev socket server)
 *   uart-echo --device PATH [--baud B]       a real serial port (a USB-UART to the board)
 *   --line-baud B   send back no faster than B baud (8N1), so a pty or socket has the
 *                   timing of a real line (tests uart-check's rate judgement)
 *   --idle-exit S   end S seconds after the last byte, once bytes have flowed (default 3)
 *   --silent        read and drop: a far end that never answers (uart-check must fail)
 * Prints "UART-ECHO-SUMMARY bytes=N" at the end.
 */
#include "xm125_fixture.h"
#include "xm125_serial.h"

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

/* SIGTERM/SIGINT end the loop, so the summary is still printed when a harness stops it. */
static volatile sig_atomic_t stop_requested;
static void on_stop(int sig)
{
    (void)sig;
    stop_requested = 1;
}

static double mono_s(void)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec / 1e9;
}

static void sleep_until(double t)
{
    double d = t - mono_s();
    if (d <= 0)
        return;
    struct timespec ts = { (time_t)d, (long)((d - (time_t)d) * 1e9) };
    nanosleep(&ts, NULL);
}

int main(int argc, char **argv)
{
    const char *mode = NULL, *path = NULL, *pty_file = NULL;
    uint32_t baud = 115200, line_baud = 0;
    double idle_exit = 3;
    bool silent = false;
    for (int i = 1; i < argc; i++) {
        const char *a = argv[i];
        if (!strcmp(a, "--pty"))
            mode = "pty";
        else if (!strcmp(a, "--silent"))
            silent = true;
        else if (!strcmp(a, "--pty-path-file") && i + 1 < argc)
            pty_file = argv[++i];
        else if (!strcmp(a, "--unix") && i + 1 < argc) {
            mode = "unix";
            path = argv[++i];
        } else if (!strcmp(a, "--device") && i + 1 < argc) {
            mode = "device";
            path = argv[++i];
        } else if (!strcmp(a, "--baud") && i + 1 < argc)
            baud = (uint32_t)strtoul(argv[++i], NULL, 0);
        else if (!strcmp(a, "--line-baud") && i + 1 < argc)
            line_baud = (uint32_t)strtoul(argv[++i], NULL, 0);
        else if (!strcmp(a, "--idle-exit") && i + 1 < argc)
            idle_exit = atof(argv[++i]);
        else {
            fprintf(stderr, "usage: uart-echo (--pty [--pty-path-file F] | --unix PATH | --device PATH [--baud B]) "
                            "[--line-baud B] [--idle-exit S]\n");
            return 2;
        }
    }
    if (!mode)
        return 2;
    int fd = -1, keep = -1;
    if (!strcmp(mode, "pty")) {
        char slave[128];
        if ((fd = xm125_open_pty(slave, sizeof slave, &keep)) < 0) {
            perror("uart-echo: pty");
            return 1;
        }
        printf("UART-ECHO PTY %s\n", slave);
        if (pty_file) {
            FILE *f = fopen(pty_file, "w");
            if (!f)
                return 1;
            fprintf(f, "%s\n", slave);
            fclose(f);
        }
    } else if (!strcmp(mode, "unix")) {
        if ((fd = xm125_connect_unix(path, 60)) < 0) {
            fprintf(stderr, "uart-echo: %s: %s\n", path, strerror(errno));
            return 1;
        }
        printf("UART-ECHO CONNECTED %s\n", path);
    } else {
        fd = open(path, O_RDWR | O_NOCTTY);
        if (fd < 0 || xm125_tty_configure(fd, baud, false) < 0) {
            fprintf(stderr, "uart-echo: %s: %s\n", path, strerror(errno));
            return 1;
        }
        printf("UART-ECHO DEVICE %s %u\n", path, (unsigned)baud);
    }
    fflush(stdout);
    uint8_t buf[512];
    unsigned long long total = 0;
    double line_free = 0, last = 0; /* 0: the line has not started */
    signal(SIGTERM, on_stop);
    signal(SIGINT, on_stop);
    while (!stop_requested) {
        long k = xm125_fd_read(fd, buf, line_baud ? 64 : sizeof buf, 200);
        if (k < 0)
            break;
        if (k == 0) {
            if (total > 0 && mono_s() - last > idle_exit)
                break;
            continue;
        }
        if (silent) {
            total += (unsigned long long)k;
            last = mono_s();
            continue;
        }
        if (line_baud) {
            /* A line with a fixed bit clock: the schedule restarts only after a real idle
             * gap, not after a late wake-up (which a loaded host makes common). */
            double now = mono_s();
            if (line_free == 0 || now - line_free > 0.1)
                line_free = now;
            line_free += (double)k * 10.0 / line_baud;
            sleep_until(line_free);
        }
        if (xm125_fd_write_all(fd, buf, (size_t)k) < 0)
            break;
        total += (unsigned long long)k;
        last = mono_s();
    }
    printf("UART-ECHO-SUMMARY bytes=%llu\n", total);
    fflush(stdout);
    if (keep >= 0) {
        sleep_until(mono_s() + 0.5);
        close(keep);
    }
    close(fd);
    return 0;
}
