#include "ecall_link.h"

#include <string.h>

#include "ecall_frame.h"

static size_t put32(uint8_t *p, uint32_t v)
{
    p[0] = (uint8_t)(v >> 24);
    p[1] = (uint8_t)(v >> 16);
    p[2] = (uint8_t)(v >> 8);
    p[3] = (uint8_t)v;
    return 4;
}

static uint32_t get32(const uint8_t *p)
{
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | p[3];
}

/* Type and payload; returns the length. */
static size_t body_of(const ecall_msg_t *m, uint8_t *b)
{
    size_t n = 0;
    b[n++] = m->type;
    switch (m->type) {
    case ECALL_MSG_HELLO:
        b[n++] = m->protocol;
        break;
    case ECALL_MSG_RX_FRAME:
        n += put32(b + n, m->rx_ms);
        b[n++] = (uint8_t)m->rssi_dbm;
        memcpy(b + n, m->body, m->body_len);
        n += m->body_len;
        break;
    case ECALL_MSG_TX_ACK:
        b[n++] = m->tag;
        n += put32(b + n, m->rx_ms);
        memcpy(b + n, m->body, m->body_len);
        n += m->body_len;
        break;
    case ECALL_MSG_TX_DONE:
        b[n++] = m->tag;
        n += put32(b + n, m->duty_ms);
        break;
    case ECALL_MSG_TX_REFUSED:
        b[n++] = m->tag;
        b[n++] = m->reason;
        break;
    case ECALL_MSG_RX_FRAME_AFC:
        n += put32(b + n, m->rx_ms);
        b[n++] = (uint8_t)m->rssi_dbm;
        b[n++] = (uint8_t)m->demmafc0;
        memcpy(b + n, m->body, m->body_len);
        n += m->body_len;
        break;
    case ECALL_MSG_RADIO:
    case ECALL_MSG_RADIO_SET:
        b[n++] = (uint8_t)((uint16_t)m->correction >> 8);
        b[n++] = (uint8_t)(uint16_t)m->correction;
        b[n++] = m->rx_bw;
        break;
    default:
        break;
    }
    return n;
}

size_t ecall_link_encode(const ecall_msg_t *m, uint8_t *out)
{
    uint8_t raw[ECALL_LINK_MAX_MESSAGE + 2];
    size_t n = body_of(m, raw);
    uint16_t c = ecall_crc16(raw, n);
    raw[n++] = (uint8_t)(c >> 8);
    raw[n++] = (uint8_t)c;
    size_t w = 0;
    out[w++] = ECALL_SLIP_END;
    for (size_t i = 0; i < n; i++) {
        if (raw[i] == ECALL_SLIP_END) {
            out[w++] = ECALL_SLIP_ESC;
            out[w++] = ECALL_SLIP_ESC_END;
        } else if (raw[i] == ECALL_SLIP_ESC) {
            out[w++] = ECALL_SLIP_ESC;
            out[w++] = ECALL_SLIP_ESC_ESC;
        } else {
            out[w++] = raw[i];
        }
    }
    out[w++] = ECALL_SLIP_END;
    return w;
}

ecall_link_err_t ecall_link_decode(const uint8_t *f, size_t len, ecall_msg_t *out)
{
    if (len < 3)
        return ECALL_LINK_LENGTH;
    size_t n = len - 2;
    if (ecall_crc16(f, n) != (uint16_t)((f[n] << 8) | f[n + 1]))
        return ECALL_LINK_CRC;
    const uint8_t *p = f + 1;
    size_t pl = n - 1;
    memset(out, 0, sizeof *out);
    out->type = f[0];
    switch (f[0]) {
    case ECALL_MSG_HELLO:
        if (pl != 1)
            return ECALL_LINK_LENGTH;
        out->protocol = p[0];
        return ECALL_LINK_OK;
    case ECALL_MSG_RX_FRAME:
        if (pl < 5 || pl - 5 > ECALL_LINK_MAX_BODY)
            return ECALL_LINK_LENGTH;
        out->rx_ms = get32(p);
        out->rssi_dbm = (int8_t)p[4];
        out->body_len = (uint8_t)(pl - 5);
        memcpy(out->body, p + 5, out->body_len);
        return ECALL_LINK_OK;
    case ECALL_MSG_TX_ACK:
        if (pl < 5 || pl - 5 > ECALL_LINK_MAX_BODY)
            return ECALL_LINK_LENGTH;
        out->tag = p[0];
        out->rx_ms = get32(p + 1);
        out->body_len = (uint8_t)(pl - 5);
        memcpy(out->body, p + 5, out->body_len);
        return ECALL_LINK_OK;
    case ECALL_MSG_TX_DONE:
        if (pl != 5)
            return ECALL_LINK_LENGTH;
        out->tag = p[0];
        out->duty_ms = get32(p + 1);
        return ECALL_LINK_OK;
    case ECALL_MSG_TX_REFUSED:
        if (pl != 2)
            return ECALL_LINK_LENGTH;
        if (p[1] < ECALL_REFUSE_LATE || p[1] > ECALL_REFUSE_MALFORMED)
            return ECALL_LINK_UNKNOWN_REFUSAL;
        out->tag = p[0];
        out->reason = p[1];
        return ECALL_LINK_OK;
    case ECALL_MSG_RX_FRAME_AFC:
        if (pl < 6 || pl - 6 > ECALL_LINK_MAX_BODY)
            return ECALL_LINK_LENGTH;
        out->rx_ms = get32(p);
        out->rssi_dbm = (int8_t)p[4];
        out->demmafc0 = (int8_t)p[5];
        out->body_len = (uint8_t)(pl - 6);
        memcpy(out->body, p + 6, out->body_len);
        return ECALL_LINK_OK;
    case ECALL_MSG_RADIO:
    case ECALL_MSG_RADIO_SET:
        if (pl != 3)
            return ECALL_LINK_LENGTH;
        out->correction = (int16_t)(uint16_t)((p[0] << 8) | p[1]);
        out->rx_bw = p[2];
        return ECALL_LINK_OK;
    default:
        return ECALL_LINK_UNKNOWN_TYPE;
    }
}

void ecall_deframer_init(ecall_deframer_t *d)
{
    memset(d, 0, sizeof *d);
}

int ecall_deframer_push(ecall_deframer_t *d, uint8_t b, ecall_msg_t *out)
{
    if (b == ECALL_SLIP_END) {
        int r = 0;
        if (d->broken != ECALL_LINK_OK) {
            r = d->broken;
        } else if (d->len > 0) {
            ecall_link_err_t e = ecall_link_decode(d->buf, d->len, out);
            r = e == ECALL_LINK_OK ? 1 : (int)e;
        }
        d->len = 0;
        d->escaped = 0;
        d->broken = ECALL_LINK_OK;
        return r;
    }
    if (d->broken != ECALL_LINK_OK)
        return 0;
    uint8_t v = b;
    if (d->escaped) {
        d->escaped = 0;
        if (b == ECALL_SLIP_ESC_END)
            v = ECALL_SLIP_END;
        else if (b == ECALL_SLIP_ESC_ESC)
            v = ECALL_SLIP_ESC;
        else {
            d->broken = ECALL_LINK_BAD_ESCAPE;
            return 0;
        }
    } else if (b == ECALL_SLIP_ESC) {
        d->escaped = 1;
        return 0;
    }
    if (d->len >= sizeof d->buf) {
        d->broken = ECALL_LINK_TOO_LONG;
        return 0;
    }
    d->buf[d->len++] = v;
    return 0;
}
