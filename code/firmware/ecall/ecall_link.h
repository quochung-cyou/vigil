/*
 * The UART link between the receiver LaunchPad (this modem) and the Room
 * Compute Unit: vigil-ecall modem.rs, byte for byte (vectors/modem.txt).
 *
 * One message per SLIP frame (RFC 1055), each `type | payload | CRC-16/CCITT-FALSE
 * over type and payload`, big-endian; an END byte before and after every frame.
 */
#ifndef ECALL_LINK_H
#define ECALL_LINK_H

#include <stddef.h>
#include <stdint.h>

#define ECALL_SLIP_END 0xC0
#define ECALL_SLIP_ESC 0xDB
#define ECALL_SLIP_ESC_END 0xDC
#define ECALL_SLIP_ESC_ESC 0xDD

/* Protocol 2: RxFrameAfc (DEMMAFC0 after each packet), Radio and RadioSet (the carrier
   correction and receive filter), for the receiver's calibration (ecall_carrier.h). */
#define ECALL_LINK_PROTOCOL 2
#define ECALL_LINK_MAX_BODY 64
/* type + the longest payload (RxFrameAfc: 6 bytes + a 64-byte packet) */
#define ECALL_LINK_MAX_MESSAGE (1 + 4 + 1 + 1 + ECALL_LINK_MAX_BODY)
/* the longest frame on the wire: every byte escaped, plus the CRC and two ENDs */
#define ECALL_LINK_MAX_WIRE (2 * (ECALL_LINK_MAX_MESSAGE + 2) + 2)

typedef enum {
    ECALL_MSG_HELLO = 0x01,
    ECALL_MSG_RX_FRAME = 0x02,
    ECALL_MSG_TX_DONE = 0x03,
    ECALL_MSG_TX_REFUSED = 0x04,
    ECALL_MSG_RX_FRAME_AFC = 0x05, /* modem -> Pi: RX_FRAME with DEMMAFC0 */
    ECALL_MSG_RADIO_SET = 0x06,    /* modem -> Pi: the radio now runs on this setting */
    ECALL_MSG_TX_ACK = 0x81,
    ECALL_MSG_RADIO = 0x82,        /* Pi -> modem: run on this carrier correction and receive filter */
} ecall_msg_type_t;

typedef enum {
    ECALL_REFUSE_LATE = 1,
    ECALL_REFUSE_DUTY_CYCLE = 2,
    ECALL_REFUSE_BUSY = 3,
    ECALL_REFUSE_MALFORMED = 4,
} ecall_refusal_t;

typedef struct {
    uint8_t type;     /* ecall_msg_type_t */
    uint8_t protocol; /* HELLO */
    uint8_t tag;      /* TX_ACK, TX_DONE, TX_REFUSED */
    uint8_t reason;   /* TX_REFUSED: ecall_refusal_t */
    int8_t rssi_dbm;  /* RX_FRAME */
    uint32_t rx_ms;   /* RX_FRAME, TX_ACK */
    uint32_t duty_ms; /* TX_DONE */
    uint8_t body_len; /* RX_FRAME, TX_ACK */
    uint8_t body[ECALL_LINK_MAX_BODY];
    int8_t demmafc0;    /* RX_FRAME_AFC */
    int16_t correction; /* RADIO, RADIO_SET: fractFreq steps */
    uint8_t rx_bw;      /* RADIO, RADIO_SET: 0 the PHY's own filter, else a SWCU185G Table 25-183 setting */
} ecall_msg_t;

typedef enum {
    ECALL_LINK_OK = 0,
    ECALL_LINK_TOO_LONG = -1,
    ECALL_LINK_CRC = -2,
    ECALL_LINK_BAD_ESCAPE = -3,
    ECALL_LINK_UNKNOWN_TYPE = -4,
    ECALL_LINK_LENGTH = -5,
    ECALL_LINK_UNKNOWN_REFUSAL = -6,
} ecall_link_err_t;

/* Write the message's SLIP frame to `out` (at least ECALL_LINK_MAX_WIRE bytes); returns its length. */
size_t ecall_link_encode(const ecall_msg_t *m, uint8_t *out);

/* Parse one unescaped frame (the bytes between two ENDs). */
ecall_link_err_t ecall_link_decode(const uint8_t *frame, size_t len, ecall_msg_t *out);

typedef struct {
    uint8_t buf[ECALL_LINK_MAX_MESSAGE + 2];
    size_t len;
    int escaped;
    ecall_link_err_t broken;
} ecall_deframer_t;

void ecall_deframer_init(ecall_deframer_t *d);

/*
 * Feed one byte from the UART. Returns 1 when it completed a message (in
 * `out`), 0 when there is nothing yet (or the frame was empty line-idle), or
 * a negative ecall_link_err_t when it completed a frame that had to be dropped.
 */
int ecall_deframer_push(ecall_deframer_t *d, uint8_t byte, ecall_msg_t *out);

#endif
