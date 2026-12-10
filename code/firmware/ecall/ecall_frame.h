/*
 * Over-the-air frames between pendant and receiver: the layout of
 * vigil-ecall frame.rs, byte for byte (vectors/frames.txt).
 *
 *   length | pendant id (4) | counter (4) | kind | battery | MIC (4) | CRC-16 (2)   frame, 17 bytes
 *   length | pendant id (4) | counter (4) | version | correction (2) | MIC (4) | CRC-16 (2)
 *                                                                                ack, 18 bytes
 *
 * Multi-byte fields big-endian. MIC: AES-128-CCM tag over the header after
 * the length byte, nonce = id | counter | direction (0 up, 1 down) | zeros.
 * CRC-16/CCITT-FALSE over the length byte and everything after it but the CRC.
 * The ack's layout version is 1; its correction is a signed change of the
 * pendant's carrier in fractFreq steps (ecall_carrier.h), under the MIC.
 */
#ifndef ECALL_FRAME_H
#define ECALL_FRAME_H

#include <stddef.h>
#include <stdint.h>

#define ECALL_BODY_BYTES 17
#define ECALL_ACK_BODY_BYTES 18
#define ECALL_ACK_VERSION 1
#define ECALL_PREAMBLE_BYTES 4
#define ECALL_SYNC_BYTES 4

typedef enum { ECALL_ALARM = 1, ECALL_CANCEL = 2, ECALL_SUPERVISION = 3 } ecall_kind_t;

typedef struct {
    uint32_t pendant;
    uint32_t counter;
    uint8_t kind;    /* ecall_kind_t */
    uint8_t battery; /* cell voltage - 1.00 V, in 10 mV steps */
} ecall_frame_t;

typedef enum {
    ECALL_FRAME_OK = 0,
    ECALL_FRAME_LENGTH = 1,
    ECALL_FRAME_CRC = 2,
    ECALL_FRAME_MIC = 3,
    ECALL_FRAME_KIND = 4,
    ECALL_FRAME_VERSION = 5, /* an ack of another layout version (its MIC verified) */
} ecall_frame_err_t;

/* CRC-16/CCITT-FALSE: polynomial 0x1021, initial value 0xFFFF, no reflection, no final xor. */
uint16_t ecall_crc16(const uint8_t *data, size_t len);

/* The battery byte for a cell voltage in mV, rounded half up, clamped to 0..255. */
uint8_t ecall_battery_byte(uint32_t cell_mv);

void ecall_frame_encode(const ecall_frame_t *f, const uint8_t key[16], uint8_t out[ECALL_BODY_BYTES]);
ecall_frame_err_t ecall_frame_decode(const uint8_t *body, size_t len, const uint8_t key[16], ecall_frame_t *out);

void ecall_ack_encode(uint32_t pendant, uint32_t counter, int16_t correction, const uint8_t key[16],
                      uint8_t out[ECALL_ACK_BODY_BYTES]);
ecall_frame_err_t ecall_ack_decode(const uint8_t *body, size_t len, const uint8_t key[16], uint32_t *pendant,
                                   uint32_t *counter, int16_t *correction);

#endif
