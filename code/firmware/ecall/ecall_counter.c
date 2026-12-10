#include "ecall_counter.h"

#include <string.h>

/* The last written word of a sector (entries only grow within a sector), and how many are written. */
static int scan(const ecall_flash_t *f, uint32_t sector, uint32_t *last, uint32_t *used)
{
    *last = 0;
    *used = 0;
    for (uint32_t w = 0; w < f->words; w++) {
        uint32_t v;
        if (f->read(f->ctx, sector, w, &v))
            return -1;
        if (v == ECALL_FLASH_ERASED)
            break;
        *last = v;
        *used = w + 1;
    }
    return 0;
}

int ecall_counter_open(ecall_counter_t *c, ecall_flash_t flash)
{
    memset(c, 0, sizeof *c);
    c->flash = flash;
    uint32_t last[2], used[2];
    for (uint32_t s = 0; s < 2; s++)
        if (scan(&flash, s, &last[s], &used[s]))
            return -1;
    /* Both may hold entries after a power loss between writing the new sector and erasing
       the old one: the larger limit is the latest. */
    c->sector = (used[1] && (!used[0] || last[1] > last[0])) ? 1 : 0;
    c->limit = last[c->sector];
    c->next = used[c->sector];
    /* The other sector must be erased before the journal turns to it again: finish an erase
       the power loss interrupted (the latest limit is safe in this sector). */
    uint32_t other = c->sector ^ 1u;
    if (used[other] && flash.erase(flash.ctx, other))
        return -1;
    return 0;
}

uint32_t ecall_counter_resume(const ecall_counter_t *c)
{
    return c->limit;
}

int ecall_counter_ensure(ecall_counter_t *c, uint32_t counter)
{
    if (counter <= c->limit)
        return 0;
    uint32_t limit = counter + (ECALL_COUNTER_BLOCK - 1);
    if (limit < counter || limit == ECALL_FLASH_ERASED)
        limit = ECALL_FLASH_ERASED - 1; /* the last block before the counter space ends */
    return ecall_journal_put(c, limit);
}

int ecall_journal_put(ecall_counter_t *c, uint32_t word)
{
    if (word <= c->limit || word == ECALL_FLASH_ERASED)
        return -2;
    const ecall_flash_t *f = &c->flash;
    if (c->next < f->words) {
        if (f->write(f->ctx, c->sector, c->next, word))
            return -1;
        c->next++;
    } else {
        /* Full: the other sector first (erased when it was last left), then erase this one. */
        uint32_t other = c->sector ^ 1u;
        if (f->write(f->ctx, other, 0, word))
            return -1;
        if (f->erase(f->ctx, c->sector))
            return -1;
        c->sector = other;
        c->next = 1;
    }
    c->limit = word;
    return 0;
}
