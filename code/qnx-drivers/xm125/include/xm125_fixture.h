/* SPDX-License-Identifier: Apache-2.0
 * Far-end helpers for test fixtures (xm125-emu, uart-echo); not part of the client library. */
#ifndef XM125_FIXTURE_H
#define XM125_FIXTURE_H

#include <stddef.h>

/* A pseudo-terminal master; the slave path goes to path, and *keep is the slave held
 * open in raw mode (nothing is echoed, and the master sees no hang-up between client
 * sessions). Returns the master fd or -1. */
int xm125_open_pty(char *path, size_t cap, int *keep);
/* Connect to a Unix socket (e.g. a QEMU "-chardev socket,server=on"), retrying until
 * timeout_s. Returns the fd or -1. */
int xm125_connect_unix(const char *path, double timeout_s);

#endif
