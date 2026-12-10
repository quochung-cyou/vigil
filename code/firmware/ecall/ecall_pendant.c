#include "ecall_pendant.h"

#include <string.h>

#include "ecall_carrier.h"

static void push(ecall_actions_t *out, ecall_act_t kind, uint8_t buzz, const ecall_frame_t *f)
{
    if (out->n >= ECALL_MAX_ACTIONS)
        return; /* cannot happen: press yields at most buzz + tx, tick at most gave-up + tx */
    ecall_action_t *a = &out->a[out->n++];
    memset(a, 0, sizeof *a);
    a->kind = kind;
    a->buzz = buzz;
    if (f)
        a->frame = *f;
}

/* xorshift64* (as pendant.rs): 53 uniform bits. */
static uint64_t next_u53(ecall_pendant_t *p)
{
    p->rng ^= p->rng >> 12;
    p->rng ^= p->rng << 25;
    p->rng ^= p->rng >> 27;
    return (p->rng * 0x2545F4914F6CDD1DULL) >> 11;
}

static uint32_t burst_gap_ms(ecall_pendant_t *p)
{
    return ECALL_BURST_GAP_MIN_MS + (uint32_t)((next_u53(p) * ECALL_BURST_GAP_SPAN_MS) >> 53);
}

static void standby_to(ecall_pendant_t *p, uint64_t t)
{
    if (t > p->last_ms)
        p->last_ms = t;
}

static ecall_frame_t new_frame(ecall_pendant_t *p, uint8_t kind)
{
    p->counter += 1; /* wraps, as wrapping_add */
    ecall_frame_t f = { p->id, p->counter, kind, ecall_battery_byte(p->cell_mv) };
    return f;
}

void ecall_pendant_init(ecall_pendant_t *p, uint32_t id, uint32_t counter_from_flash, uint64_t t0_ms)
{
    memset(p, 0, sizeof *p);
    p->id = id;
    p->counter = counter_from_flash;
    p->next_supervision_ms = t0_ms + ECALL_SUPERVISION_MS;
    p->last_ms = t0_ms;
    p->rng = ((uint64_t)id * 0x9E3779B97F4A7C15ULL) | 1;
    p->cell_mv = 3000;
}

static void open_event(ecall_pendant_t *p, uint8_t kind, uint64_t t)
{
    p->frame = new_frame(p, kind);
    p->pending = true;
    p->first_ms = t;
    p->attempts = 0;
    p->next_ms = t;
}

void ecall_pendant_press(ecall_pendant_t *p, uint64_t t_ms, ecall_actions_t *out)
{
    out->n = 0;
    standby_to(p, t_ms);
    open_event(p, ECALL_ALARM, t_ms);
    push(out, ECALL_ACT_BUZZ, 1, NULL);
    ecall_actions_t more;
    ecall_pendant_tick(p, t_ms, &more);
    for (unsigned i = 0; i < more.n; i++)
        push(out, more.a[i].kind, more.a[i].buzz, &more.a[i].frame);
}

void ecall_pendant_hold_cancel(ecall_pendant_t *p, uint64_t t_ms, ecall_actions_t *out)
{
    standby_to(p, t_ms);
    open_event(p, ECALL_CANCEL, t_ms);
    ecall_pendant_tick(p, t_ms, out);
}

void ecall_pendant_tick(ecall_pendant_t *p, uint64_t t_ms, ecall_actions_t *out)
{
    out->n = 0;
    standby_to(p, t_ms);
    uint32_t sent_attempt = 0;
    if (p->pending && t_ms >= p->next_ms) {
        if (t_ms - p->first_ms > ECALL_GIVE_UP_MS) {
            ecall_frame_t f = p->frame;
            p->pending = false;
            p->next_supervision_ms = t_ms + ECALL_SUPERVISION_MS;
            push(out, ECALL_ACT_GAVE_UP, 0, &f);
        } else {
            p->attempts += 1;
            push(out, ECALL_ACT_TX, 0, &p->frame);
            p->has_tx = true;
            p->tx_counter = p->frame.counter;
            sent_attempt = p->attempts;
        }
    }
    if (sent_attempt) {
        uint64_t wait = sent_attempt < ECALL_BURST_ATTEMPTS ? burst_gap_ms(p) : ECALL_SLOW_RETRY_MS;
        p->next_ms = t_ms + wait;
    }
    if (!p->pending && t_ms >= p->next_supervision_ms) {
        ecall_frame_t f = new_frame(p, ECALL_SUPERVISION);
        p->next_supervision_ms = t_ms + ECALL_SUPERVISION_MS;
        p->has_tx = true;
        p->tx_counter = f.counter;
        push(out, ECALL_ACT_TX, 0, &f);
    }
}

void ecall_pendant_set_carrier(ecall_pendant_t *p, int32_t steps)
{
    p->carrier = steps;
}

void ecall_pendant_on_ack(ecall_pendant_t *p, uint32_t pendant, uint32_t counter, int16_t correction,
                          ecall_actions_t *out)
{
    out->n = 0;
    if (pendant != p->id || !p->has_tx || p->tx_counter != counter)
        return;
    if (correction != 0 && !(p->has_corrected && p->corrected_counter == counter)) {
        p->has_corrected = true;
        p->corrected_counter = counter;
        int32_t total = ecall_carrier_apply(p->carrier, correction);
        if (total != p->carrier) {
            p->carrier = total;
            push(out, ECALL_ACT_RETUNE, 0, NULL);
            out->a[out->n - 1].steps = total;
        }
    }
    ecall_actions_t acked;
    ecall_pendant_acked(p, counter, &acked);
    for (unsigned i = 0; i < acked.n; i++)
        push(out, acked.a[i].kind, acked.a[i].buzz, &acked.a[i].frame);
}

void ecall_pendant_acked(ecall_pendant_t *p, uint32_t counter, ecall_actions_t *out)
{
    out->n = 0;
    if (!p->pending || p->frame.counter != counter)
        return;
    uint8_t kind = p->frame.kind;
    p->pending = false;
    p->next_supervision_ms = p->last_ms + ECALL_SUPERVISION_MS;
    push(out, ECALL_ACT_BUZZ, kind == ECALL_ALARM ? 2 : 1, NULL);
}

uint64_t ecall_pendant_next_wake(const ecall_pendant_t *p)
{
    return p->pending ? p->next_ms : p->next_supervision_ms;
}

uint32_t ecall_pendant_counter(const ecall_pendant_t *p)
{
    return p->counter;
}
