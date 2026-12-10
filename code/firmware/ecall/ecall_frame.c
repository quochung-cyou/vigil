#include "ecall_frame.h"

#include <string.h>

#include "ecall_ccm.h"

#define UP 0
#define DOWN 1

uint16_t ecall_crc16(const uint8_t *data, size_t len)
{
    uint16_t crc = 0xFFFF;
    for (size_t i = 0; i < len; i++) {
        crc = (uint16_t)(crc ^ (data[i] << 8));
        for (int b = 0; b < 8; b++) {
            uint16_t top = crc & 0x8000u;
            crc = (uint16_t)(crc << 1);
            if (top)
                crc = (uint16_t)(crc ^ 0x1021u);
        }
    }
    return crc;
}

uint8_t ecall_battery_byte(uint32_t cell_mv)
{
    if (cell_mv <= 1000)
        return 0;
    uint32_t b = (cell_mv - 1000 + 5) / 10;
    return b > 255 ? 255 : (uint8_t)b;
}

static void put32(uint8_t *p, uint32_t v)
{
    p[0] = (uint8_t)(v >> 24);
    p[1] = (uint8_t)(v >> 16);
    p[2] = (uint8_t)(v >> 8);
    p[3] = (uint8_t)v;
}

static uint32_t get32(const uint8_t *p)
{
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | p[3];
}

static void mic(const uint8_t key[16], uint32_t pendant, uint32_t counter, uint8_t dir, const uint8_t *aad,
                size_t aad_len, uint8_t tag[4])
{
    uint8_t nonce[ECALL_CCM_NONCE_BYTES];
    memset(nonce, 0, sizeof nonce);
    put32(nonce, pendant);
    put32(nonce + 4, counter);
    nonce[8] = dir;
    ecall_ccm_tag(key, nonce, aad, aad_len, tag);
}

static void put_crc(uint8_t *body, size_t len)
{
    uint16_t c = ecall_crc16(body, len - 2);
    body[len - 2] = (uint8_t)(c >> 8);
    body[len - 1] = (uint8_t)c;
}

static int crc_ok(const uint8_t *body, size_t len)
{
    return ecall_crc16(body, len - 2) == (uint16_t)((body[len - 2] << 8) | body[len - 1]);
}

/* Constant-time comparison of two tags, so a forger learns nothing from timing. */
static int tag_eq(const uint8_t *a, const uint8_t *b)
{
    uint8_t d = 0;
    for (int i = 0; i < 4; i++)
        d |= (uint8_t)(a[i] ^ b[i]);
    return d == 0;
}

void ecall_frame_encode(const ecall_frame_t *f, const uint8_t key[16], uint8_t out[ECALL_BODY_BYTES])
{
    out[0] = ECALL_BODY_BYTES - 3;
    put32(out + 1, f->pendant);
    put32(out + 5, f->counter);
    out[9] = f->kind;
    out[10] = f->battery;
    mic(key, f->pendant, f->counter, UP, out + 1, 10, out + 11);
    put_crc(out, ECALL_BODY_BYTES);
}

ecall_frame_err_t ecall_frame_decode(const uint8_t *body, size_t len, const uint8_t key[16], ecall_frame_t *out)
{
    if (len != ECALL_BODY_BYTES || body[0] != ECALL_BODY_BYTES - 3)
        return ECALL_FRAME_LENGTH;
    if (!crc_ok(body, len))
        return ECALL_FRAME_CRC;
    uint32_t pendant = get32(body + 1), counter = get32(body + 5);
    uint8_t t[4];
    mic(key, pendant, counter, UP, body + 1, 10, t);
    if (!tag_eq(t, body + 11))
        return ECALL_FRAME_MIC;
    if (body[9] < ECALL_ALARM || body[9] > ECALL_SUPERVISION)
        return ECALL_FRAME_KIND;
    out->pendant = pendant;
    out->counter = counter;
    out->kind = body[9];
    out->battery = body[10];
    return ECALL_FRAME_OK;
}

void ecall_ack_encode(uint32_t pendant, uint32_t counter, int16_t correction, const uint8_t key[16],
                      uint8_t out[ECALL_ACK_BODY_BYTES])
{
    uint16_t c = (uint16_t)correction;
    out[0] = ECALL_ACK_BODY_BYTES - 3;
    put32(out + 1, pendant);
    put32(out + 5, counter);
    out[9] = ECALL_ACK_VERSION;
    out[10] = (uint8_t)(c >> 8);
    out[11] = (uint8_t)c;
    mic(key, pendant, counter, DOWN, out + 1, 11, out + 12);
    put_crc(out, ECALL_ACK_BODY_BYTES);
}

ecall_frame_err_t ecall_ack_decode(const uint8_t *body, size_t len, const uint8_t key[16], uint32_t *pendant,
                                   uint32_t *counter, int16_t *correction)
{
    if (len != ECALL_ACK_BODY_BYTES || body[0] != ECALL_ACK_BODY_BYTES - 3)
        return ECALL_FRAME_LENGTH;
    if (!crc_ok(body, len))
        return ECALL_FRAME_CRC;
    uint32_t p = get32(body + 1), c = get32(body + 5);
    uint8_t t[4];
    /* The version and the correction are associated data too: a forged correction fails here. */
    mic(key, p, c, DOWN, body + 1, 11, t);
    if (!tag_eq(t, body + 12))
        return ECALL_FRAME_MIC;
    if (body[9] != ECALL_ACK_VERSION)
        return ECALL_FRAME_VERSION;
    *pendant = p;
    *counter = c;
    *correction = (int16_t)(uint16_t)((body[10] << 8) | body[11]);
    return ECALL_FRAME_OK;
}
