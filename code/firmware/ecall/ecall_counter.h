/*
 * The pendant's frame counter in flash: it must never repeat, across resets
 * and power loss, or a recorded alarm could be replayed (vigil-ecall frame.rs).
 *
 * Writing every counter would wear the flash out (a check-in every 10 min is
 * 52,560 a year), so counters are reserved in blocks [D]: the flash holds a
 * journal of limits, "counters up to L may have been used". Before a frame
 * with counter c goes on air, ecall_counter_ensure(c) makes sure the latest
 * limit is at least c, writing c + ECALL_COUNTER_BLOCK - 1 when it is not.
 * After a reset the pendant resumes from the latest limit, so the rest of a
 * block is skipped, never reused.
 *
 * The journal is two flash sectors of 32-bit words used in turn. When one is
 * full, the next limit is written to the other (already erased) sector first,
 * and only then is the full one erased: a power loss at any point leaves the
 * latest limit in flash. The latest limit is the largest entry in either sector.
 */
#ifndef ECALL_COUNTER_H
#define ECALL_COUNTER_H

#include <stdint.h>

#define ECALL_COUNTER_BLOCK 64u
#define ECALL_FLASH_ERASED 0xFFFFFFFFu

/* One flash sector seen as words; the target maps it onto TI's NVS driver. 0 = success. */
typedef struct {
    int (*read)(void *ctx, uint32_t sector, uint32_t word, uint32_t *value);
    int (*write)(void *ctx, uint32_t sector, uint32_t word, uint32_t value);
    int (*erase)(void *ctx, uint32_t sector);
    void *ctx;
    uint32_t words; /* per sector */
} ecall_flash_t;

typedef struct {
    ecall_flash_t flash;
    uint32_t limit;   /* the latest limit in flash */
    uint32_t sector;  /* the sector it is in */
    uint32_t next;    /* the next free word in that sector */
} ecall_counter_t;

/* Scan both sectors. Returns 0, or -1 on a flash error. */
int ecall_counter_open(ecall_counter_t *c, ecall_flash_t flash);

/* The counter to resume from after a reset: every counter up to it may have been used. */
uint32_t ecall_counter_resume(const ecall_counter_t *c);

/* Make sure `counter` is covered by a limit in flash before it goes on air. 0, or -1 on a flash error. */
int ecall_counter_ensure(ecall_counter_t *c, uint32_t counter);

/*
 * The journal's own step, for any record kept the same way (ecall_carrier.c keeps the
 * carrier correction in a journal of its own): write `word`, which must be larger than
 * the latest (`c->limit`) and not ECALL_FLASH_ERASED, with the same two-sector rule.
 * 0, -1 on a flash error, -2 if `word` is not larger.
 */
int ecall_journal_put(ecall_counter_t *c, uint32_t word);

#endif
