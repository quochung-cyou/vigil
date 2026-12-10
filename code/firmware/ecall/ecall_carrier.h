/*
 * The carrier correction (vigil-ecall calibration.rs; vectors/radio.txt and
 * vectors/pendant.txt replay both): each unit's TCXO error removed in the
 * synthesiser's word.
 *
 * - The word: CMD_FS (0x0803, TI SWCU185G Table 25-25) tunes to
 *   frequency + fractFreq / 65536 MHz, 15.26 Hz per step; CMD_MODIFY_FS (0x0013,
 *   §25.3.3.2.19) changes it without recalibration. A correction is a signed number
 *   of steps added to the PHY's word for 869.225 MHz (0x0365, 0x399A: TI SysConfig's).
 * - The pendant takes a change from an authenticated ack (ecall_frame.c), clamped to
 *   ±ECALL_CARRIER_MAX_STEP per ack and ±ECALL_CARRIER_MAX_TOTAL in all.
 * - The pendant keeps its total in flash like its counter: a journal of words
 *   (sequence << 16 | steps), in two sectors of their own, on ecall_counter.c's rule
 *   (the latest word is the largest). The dock's correction comes with the pairing
 *   record and stands until the first change; the dock erases the journal when it
 *   writes a pairing.
 * - The receiver modem reads the demodulator's frequency-offset estimate after each
 *   packet: DEMMAFC0[7:0], signed, fdev / 64 per LSB (37.5 Hz at 2.4 kHz), with
 *   CMD_READ_RFREG (0x0601) (SimpleLink CC13xx/CC26xx SDK 8.33.00.16, Proprietary RF
 *   User's Guide, "Migrating from CC1101" §14.1). UNVERIFIED ON HARDWARE: the guide's
 *   text gives 0x4004_51C0 for this family, its code reads 0x5154 (the CC13x0
 *   address); this build reads 0x51C0. To be checked on a radio, with the sign.
 */
#ifndef ECALL_CARRIER_H
#define ECALL_CARRIER_H

#include <stdint.h>

#include "ecall_counter.h"

#define ECALL_CARRIER_NOMINAL_MHZ 0x0365u
#define ECALL_CARRIER_NOMINAL_FRACT 0x399Au
#define ECALL_CARRIER_MAX_STEP 32
#define ECALL_CARRIER_MAX_TOTAL 456

#define ECALL_CMD_FS 0x0803u
#define ECALL_CMD_MODIFY_FS 0x0013u
#define ECALL_CMD_READ_RFREG 0x0601u
/* UNVERIFIED ON HARDWARE (see above): the offset into the RF core register bank 0x4004_0000. */
#define ECALL_DEMMAFC0_RFREG 0x51C0u
#define ECALL_DEMMAFC0_RFREG_CC13X0 0x5154u

/* CMD_FS's (frequency, fractFreq) for the PHY's carrier corrected by `steps`. */
void ecall_carrier_word(int32_t steps, uint16_t *mhz, uint16_t *fract);

/* A total after an ack's `step`: the step clamped to ±MAX_STEP, the total to ±MAX_TOTAL. */
int32_t ecall_carrier_apply(int32_t total, int16_t step);

typedef struct {
    ecall_counter_t journal;
    int32_t steps;
} ecall_carrier_store_t;

/*
 * Open the journal on `flash` (two sectors). The total is its latest entry, or
 * `from_pairing` (the dock's) if it has none. 0, or -1 on a flash error.
 */
int ecall_carrier_open(ecall_carrier_store_t *s, ecall_flash_t flash, int16_t from_pairing);

/*
 * Keep `steps` as the total before the radio is retuned to it. 0; -1 on a flash
 * error; -2 when the journal's sequence is spent (65 534 writes per pairing [D]:
 * at most 4 corrections a day, about 45 years): the total stays as it was.
 */
int ecall_carrier_keep(ecall_carrier_store_t *s, int32_t steps);

#endif
