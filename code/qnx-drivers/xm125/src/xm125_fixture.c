/* SPDX-License-Identifier: Apache-2.0
 * Far-end helpers for test fixtures (xm125-emu, uart-echo); not part of the client library. */
#define _GNU_SOURCE /* posix_openpt, ptsname on glibc */
#include "xm125_fixture.h"
#include "xm125_serial.h"

#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

int xm125_open_pty(char *path, size_t cap, int *keep)
{
    int fd = posix_openpt(O_RDWR | O_NOCTTY);
    if (fd < 0 || grantpt(fd) < 0 || unlockpt(fd) < 0)
        return -1;
    const char *slave = ptsname(fd);
    if (!slave || strlen(slave) + 1 > cap)
        return -1;
    strcpy(path, slave);
    *keep = open(slave, O_RDWR | O_NOCTTY);
    if (*keep < 0 || xm125_tty_configure(*keep, 115200, false) < 0)
        return -1;
    return fd;
}

int xm125_connect_unix(const char *path, double timeout_s)
{
    struct sockaddr_un sa;
    memset(&sa, 0, sizeof sa);
    sa.sun_family = AF_UNIX;
    if (strlen(path) >= sizeof sa.sun_path) {
        errno = ENAMETOOLONG;
        return -1;
    }
    strcpy(sa.sun_path, path);
    struct timespec t0, t1;
    clock_gettime(CLOCK_MONOTONIC, &t0);
    for (;;) {
        int fd = socket(AF_UNIX, SOCK_STREAM, 0);
        if (fd >= 0 && connect(fd, (struct sockaddr *)&sa, sizeof sa) == 0)
            return fd;
        int e = errno;
        if (fd >= 0)
            close(fd);
        clock_gettime(CLOCK_MONOTONIC, &t1);
        if ((double)(t1.tv_sec - t0.tv_sec) + (t1.tv_nsec - t0.tv_nsec) / 1e9 > timeout_s) {
            errno = e;
            return -1;
        }
        struct timespec ts = { 0, 200000000L };
        nanosleep(&ts, NULL);
    }
}
