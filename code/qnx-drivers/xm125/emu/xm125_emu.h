/* SPDX-License-Identifier: Apache-2.0
 * xm125-emu: the far end of the serial line, playing an XM125 running the
 * Exploration Server, from the same published protocol (../../SOURCES.md).
 * It checks what the client sends (exact key sets, value types and ranges)
 * and streams a deterministic synthetic IQ pattern, or IQ frames from a file.
 * The pattern is a test signal, not a radar model. */
#ifndef XM125_EMU_H
#define XM125_EMU_H

#include <stdbool.h>
#include <stdint.h>

struct xm125_emu_stats;

struct xm125_emu_opts {
    const char *rss_version;   /* reported in get_system_info */
    bool iq_imb_key;           /* expect iq_imbalance_compensation in subsweeps (latest protocol) */
    uint32_t max_baudrate;     /* reported; set_uart_baudrate above it is refused */
    uint32_t ticks_per_second;
    uint32_t tick0;            /* first tick (near 2^32 to exercise unwrapping) */
    uint32_t line_baud;        /* pace output at this line rate (8N1, 10 bits/byte); 0 = no pacing */
    bool line_follows_baud;    /* pacing follows set_uart_baudrate */
    double target_m, breath_hz, breath_amp_m, amplitude, noise;
    uint32_t seed;
    const char *iq_file;       /* raw little-endian int16 (re, im) pairs, frame after frame */
    uint64_t max_frames;       /* stop streaming after this many (0 = until stop_streaming) */
    bool exit_on_stop;         /* end the session after stop_streaming is answered */
    int temperature;
    int verbose;
    /* Called after each stop_streaming is answered (with the stats of that streaming
     * session: frames, bytes, CRC and delays restart at every start_streaming). */
    void (*on_session_end)(const struct xm125_emu_stats *st, void *ud);
    void *session_ud;
};

struct xm125_emu_stats {
    uint64_t frames, payload_bytes, header_bytes, commands, noise_lines, errors, delayed;
    uint32_t crc32;            /* CRC-32 over every payload sent, as the client computes it */
    uint32_t baud;             /* last rate set by set_uart_baudrate (or the start rate) */
    bool setup_ok, started, stopped;
    char last_error[200];
    uint32_t frame_points;
};

void xm125_emu_defaults(struct xm125_emu_opts *o);

/* Serve one session on fd. set_baud (may be NULL) is called after the
 * set_uart_baudrate acknowledgement has been written. Returns 0 when the
 * session ended normally (stop answered with exit_on_stop, or end of input
 * after a stop), <0 on an I/O error. */
int xm125_emu_serve(int fd, const struct xm125_emu_opts *o, struct xm125_emu_stats *st,
                    int (*set_baud)(int fd, uint32_t baud, void *ud), void *ud);

/* Fill one synthetic frame (deterministic in frame index and options). */
void xm125_emu_pattern(const struct xm125_emu_opts *o, const void *sensor_config, uint64_t frame, int16_t *out);

#endif
