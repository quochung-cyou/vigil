/*
 * The pendant's behaviour, as vigil-ecall pendant.rs specifies it, on the
 * firmware's millisecond clock (vectors/pendant.txt replays both):
 *
 * - Press: send Alarm, listen 30 ms for the acknowledgement, retry the same
 *   frame up to 5 times (ECALL_BURST_ATTEMPTS, 6 transmissions in all) at
 *   0.5-1.5 s random gaps (whole ms), then every 30 s, giving up after 10 min.
 *   One buzz on press, two on the acknowledgement.
 * - Hold 3 s while an alarm is open: send Cancel (same retries); one buzz on its ack.
 * - Every 10 min with nothing pending: a Supervision frame with the cell voltage.
 * - Retries of one event reuse its counter; a new event takes the next one.
 *
 * Pure logic: no radio, timer or flash. target/pendant_main.c runs it on the
 * CC1312R, transmits what it asks for, sleeps until ecall_pendant_next_wake,
 * and persists ecall_pendant_counter before each new frame goes on air.
 */
#ifndef ECALL_PENDANT_H
#define ECALL_PENDANT_H

#include <stdbool.h>
#include <stdint.h>

#include "ecall_frame.h"

#define ECALL_ACK_WINDOW_MS 30u
#define ECALL_BURST_ATTEMPTS 6u
#define ECALL_BURST_GAP_MIN_MS 500u
#define ECALL_BURST_GAP_SPAN_MS 1000u
#define ECALL_SLOW_RETRY_MS 30000u
#define ECALL_GIVE_UP_MS 600000u
#define ECALL_SUPERVISION_MS 600000u

typedef enum { ECALL_ACT_BUZZ = 1, ECALL_ACT_TX = 2, ECALL_ACT_GAVE_UP = 3, ECALL_ACT_RETUNE = 4 } ecall_act_t;

typedef struct {
    ecall_act_t kind;
    uint8_t buzz;        /* ECALL_ACT_BUZZ: how many times */
    ecall_frame_t frame; /* ECALL_ACT_TX: transmit it, then listen ECALL_ACK_WINDOW_MS; GAVE_UP: the event */
    int32_t steps;       /* ECALL_ACT_RETUNE: keep this total carrier correction in flash, then retune */
} ecall_action_t;

#define ECALL_MAX_ACTIONS 3

typedef struct {
    unsigned n;
    ecall_action_t a[ECALL_MAX_ACTIONS];
} ecall_actions_t;

typedef struct {
    uint32_t id;
    uint32_t counter;
    bool pending;
    ecall_frame_t frame;
    uint64_t first_ms;
    uint64_t next_ms;
    uint32_t attempts;
    uint64_t next_supervision_ms;
    uint64_t last_ms;
    uint64_t rng;
    uint32_t cell_mv;
    int32_t carrier;            /* the carrier correction the radio runs on, fractFreq steps */
    bool has_tx;                /* a frame has been sent: tx_counter is its counter */
    uint32_t tx_counter;
    bool has_corrected;         /* corrected_counter's ack correction was taken */
    uint32_t corrected_counter;
} ecall_pendant_t;

/* `counter_from_flash`: the last counter used before this boot (never reused). */
void ecall_pendant_init(ecall_pendant_t *p, uint32_t id, uint32_t counter_from_flash, uint64_t t0_ms);
void ecall_pendant_press(ecall_pendant_t *p, uint64_t t_ms, ecall_actions_t *out);
void ecall_pendant_hold_cancel(ecall_pendant_t *p, uint64_t t_ms, ecall_actions_t *out);
void ecall_pendant_tick(ecall_pendant_t *p, uint64_t t_ms, ecall_actions_t *out);
/* A valid acknowledgement for `counter` arrived inside the listen window. */
void ecall_pendant_acked(ecall_pendant_t *p, uint32_t counter, ecall_actions_t *out);
uint64_t ecall_pendant_next_wake(const ecall_pendant_t *p);
uint32_t ecall_pendant_counter(const ecall_pendant_t *p);

/* The carrier correction from flash at boot (ecall_carrier_open), or put back when it could not be kept. */
void ecall_pendant_set_carrier(ecall_pendant_t *p, int32_t steps);

/*
 * An ack whose MIC verified arrived in the listen window (pendant.rs on_ack). Only the
 * ack of the frame just sent counts: its correction is taken once per counter, clamped
 * (ecall_carrier_apply), as ECALL_ACT_RETUNE with the new total; then it acknowledges
 * the pending event as ecall_pendant_acked does.
 */
void ecall_pendant_on_ack(ecall_pendant_t *p, uint32_t pendant, uint32_t counter, int16_t correction,
                          ecall_actions_t *out);

#endif
