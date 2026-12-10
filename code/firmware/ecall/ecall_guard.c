#include "ecall_guard.h"

#include <string.h>

#include "ecall_frame.h"
#include "ecall_link.h"

void ecall_guard_init(ecall_guard_t *g)
{
    memset(g, 0, sizeof *g);
}

uint32_t ecall_airtime_us(size_t body_len)
{
    uint64_t bits = (uint64_t)(ECALL_PREAMBLE_BYTES + ECALL_SYNC_BYTES + body_len) * 8u;
    return (uint32_t)((bits * 1000000u + ECALL_BIT_RATE - 1) / ECALL_BIT_RATE);
}

/* Forget transmissions that started an hour or more ago. */
static void expire(ecall_guard_t *g, uint32_t now_ms)
{
    while (g->count && (uint32_t)(now_ms - g->t_ms[g->head]) >= ECALL_DUTY_WINDOW_MS) {
        g->used_us -= g->air_us[g->head];
        g->head = (g->head + 1) % ECALL_GUARD_SLOTS;
        g->count--;
    }
}

int ecall_guard_admit(ecall_guard_t *g, uint32_t now_ms, uint32_t rx_ms, const uint8_t *body, size_t len)
{
    if (len < 3 || len > ECALL_LINK_MAX_BODY || body[0] != len - 3 ||
        ecall_crc16(body, len - 2) != (uint16_t)((body[len - 2] << 8) | body[len - 1]))
        return ECALL_REFUSE_MALFORMED;
    if ((uint32_t)(now_ms - rx_ms) > ECALL_ACK_DEADLINE_MS)
        return ECALL_REFUSE_LATE;
    if (g->busy)
        return ECALL_REFUSE_BUSY;
    expire(g, now_ms);
    uint32_t air = ecall_airtime_us(len);
    if (g->count == ECALL_GUARD_SLOTS || g->used_us + air > ECALL_DUTY_BUDGET_US)
        return ECALL_REFUSE_DUTY_CYCLE;
    uint32_t slot = (g->head + g->count) % ECALL_GUARD_SLOTS;
    g->t_ms[slot] = now_ms;
    g->air_us[slot] = air;
    g->count++;
    g->used_us += air;
    g->busy = true;
    return 0;
}

void ecall_guard_tx_done(ecall_guard_t *g)
{
    g->busy = false;
}

uint32_t ecall_guard_duty_ms(ecall_guard_t *g, uint32_t now_ms)
{
    expire(g, now_ms);
    return (g->used_us + 999u) / 1000u;
}
