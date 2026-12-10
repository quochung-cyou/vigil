/*
 * The modem's own rules for what it transmits, whatever the Pi asks:
 *
 * - an acknowledgement starts at most ECALL_ACK_DEADLINE_MS after the end of
 *   the packet it answers, or the pendant has stopped listening (modem.rs);
 * - its airtime over any rolling hour stays within 0.1 %, 3.6 s
 *   (ETSI EN 300 220-3-1 V2.1.1 Table 3, 869.200-869.250 MHz) [S];
 * - one transmission at a time;
 * - the packet is well formed: its length byte and CRC-16 agree with it
 *   (the radio then sends the payload and computes the same CRC itself).
 *
 * The Pi keeps a quarter of the hour for alarm acknowledgements
 * (receiver.rs ALARM_RESERVE), so the duty-cycle refusal is the last line,
 * not the way check-ins are rationed.
 */
#ifndef ECALL_GUARD_H
#define ECALL_GUARD_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define ECALL_ACK_DEADLINE_MS 20u
#define ECALL_DUTY_WINDOW_MS 3600000u
#define ECALL_DUTY_BUDGET_US 3600000u
/* Records of the last hour's transmissions: 3.6 s / 21.7 ms per ack = 166 at most. */
#define ECALL_GUARD_SLOTS 256u
#define ECALL_BIT_RATE 9600u

typedef struct {
    uint32_t t_ms[ECALL_GUARD_SLOTS];
    uint32_t air_us[ECALL_GUARD_SLOTS];
    uint32_t head;  /* oldest record */
    uint32_t count;
    uint32_t used_us;
    bool busy;
} ecall_guard_t;

void ecall_guard_init(ecall_guard_t *g);

/* Airtime of a packet whose bytes after the sync word are `body_len`, µs, rounded up. */
uint32_t ecall_airtime_us(size_t body_len);

/*
 * May the modem transmit `body` now (`now_ms`), answering the packet that ended at
 * `rx_ms`? Returns 0 and records the transmission (busy until ecall_guard_tx_done),
 * or the ecall_refusal_t reason. Times are the modem's ms clock; differences are
 * taken modulo 2^32, so the clock may wrap.
 */
int ecall_guard_admit(ecall_guard_t *g, uint32_t now_ms, uint32_t rx_ms, const uint8_t *body, size_t len);

void ecall_guard_tx_done(ecall_guard_t *g);

/* The airtime of the last hour, ms (rounded up), as TxDone reports it. */
uint32_t ecall_guard_duty_ms(ecall_guard_t *g, uint32_t now_ms);

#endif
