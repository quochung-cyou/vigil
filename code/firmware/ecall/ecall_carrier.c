#include "ecall_carrier.h"

void ecall_carrier_word(int32_t steps, uint16_t *mhz, uint16_t *fract)
{
    int64_t total = (int64_t)ECALL_CARRIER_NOMINAL_MHZ * 65536 + ECALL_CARRIER_NOMINAL_FRACT + steps;
    *mhz = (uint16_t)(total >> 16);
    *fract = (uint16_t)(total & 0xFFFF);
}

int32_t ecall_carrier_apply(int32_t total, int16_t step)
{
    int32_t s = step;
    if (s > ECALL_CARRIER_MAX_STEP)
        s = ECALL_CARRIER_MAX_STEP;
    if (s < -ECALL_CARRIER_MAX_STEP)
        s = -ECALL_CARRIER_MAX_STEP;
    int32_t t = total + s;
    if (t > ECALL_CARRIER_MAX_TOTAL)
        t = ECALL_CARRIER_MAX_TOTAL;
    if (t < -ECALL_CARRIER_MAX_TOTAL)
        t = -ECALL_CARRIER_MAX_TOTAL;
    return t;
}

int ecall_carrier_open(ecall_carrier_store_t *s, ecall_flash_t flash, int16_t from_pairing)
{
    if (ecall_counter_open(&s->journal, flash))
        return -1;
    uint32_t w = s->journal.limit;
    s->steps = w ? (int16_t)(uint16_t)(w & 0xFFFFu) : from_pairing;
    return 0;
}

int ecall_carrier_keep(ecall_carrier_store_t *s, int32_t steps)
{
    uint32_t seq = (s->journal.limit >> 16) + 1u;
    if (seq > 0xFFFEu)
        return -2;
    int r = ecall_journal_put(&s->journal, (seq << 16) | (uint32_t)(uint16_t)(int16_t)steps);
    if (r == 0)
        s->steps = steps;
    return r;
}
