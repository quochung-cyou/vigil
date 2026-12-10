/*
 * AES-128 encryption, FIPS 197 (Nov 2001, updated May 2023).
 *
 * The S-box is computed from its definition (section 5.1.1: the
 * multiplicative inverse in GF(2^8) modulo x^8 + x^4 + x^3 + x + 1, then
 * the affine transformation with constant 0x63) rather than typed in, so
 * there is no table to mistype. Checked against FIPS 197 Appendix C.1 and
 * against vigil-ecall's AES (vectors/frames.txt).
 *
 * The pendant runs this same code, so the device runs exactly what the
 * host tests check [D]. The CC1312R's AES accelerator is not used.
 */
#include "ecall_aes.h"

#include <string.h>

static uint8_t sbox[256];
static int sbox_ready;

/* Multiply by x in GF(2^8). */
static uint8_t xtime(uint8_t a)
{
    return (uint8_t)((a << 1) ^ ((a & 0x80) ? 0x1B : 0x00));
}

static uint8_t gmul(uint8_t a, uint8_t b)
{
    uint8_t p = 0;
    while (b) {
        if (b & 1)
            p ^= a;
        a = xtime(a);
        b >>= 1;
    }
    return p;
}

static uint8_t rotl8(uint8_t x, int s)
{
    return (uint8_t)((x << s) | (x >> (8 - s)));
}

static void build_sbox(void)
{
    for (int x = 0; x < 256; x++) {
        /* x^254 = x^-1 in GF(2^8) (and 0 for 0). */
        uint8_t inv = 1, base = (uint8_t)x;
        for (int e = 254; e; e >>= 1) {
            if (e & 1)
                inv = gmul(inv, base);
            base = gmul(base, base);
        }
        if (x == 0)
            inv = 0;
        sbox[x] = (uint8_t)(inv ^ rotl8(inv, 1) ^ rotl8(inv, 2) ^ rotl8(inv, 3) ^ rotl8(inv, 4) ^ 0x63);
    }
    sbox_ready = 1;
}

void ecall_aes128_init(ecall_aes128_t *ctx, const uint8_t key[16])
{
    if (!sbox_ready)
        build_sbox();
    uint8_t rcon = 0x01;
    memcpy(ctx->round_keys[0], key, 16);
    for (int r = 1; r <= 10; r++) {
        const uint8_t *p = ctx->round_keys[r - 1];
        uint8_t *k = ctx->round_keys[r];
        /* RotWord, SubWord, Rcon on the previous round key's last word. */
        uint8_t t[4] = { sbox[p[13]], sbox[p[14]], sbox[p[15]], sbox[p[12]] };
        t[0] ^= rcon;
        rcon = xtime(rcon);
        for (int i = 0; i < 4; i++)
            k[i] = p[i] ^ t[i];
        for (int i = 4; i < 16; i++)
            k[i] = p[i] ^ k[i - 4];
    }
}

static void add_round_key(uint8_t s[16], const uint8_t k[16])
{
    for (int i = 0; i < 16; i++)
        s[i] ^= k[i];
}

/* SubBytes and ShiftRows together; the state is column-major (s[r + 4c]). */
static void sub_shift(uint8_t s[16])
{
    uint8_t t[16];
    for (int c = 0; c < 4; c++)
        for (int r = 0; r < 4; r++)
            t[r + 4 * c] = sbox[s[r + 4 * ((c + r) & 3)]];
    memcpy(s, t, 16);
}

static void mix_columns(uint8_t s[16])
{
    for (int c = 0; c < 4; c++) {
        uint8_t *col = s + 4 * c;
        uint8_t a0 = col[0], a1 = col[1], a2 = col[2], a3 = col[3];
        uint8_t all = a0 ^ a1 ^ a2 ^ a3;
        col[0] ^= all ^ xtime(a0 ^ a1);
        col[1] ^= all ^ xtime(a1 ^ a2);
        col[2] ^= all ^ xtime(a2 ^ a3);
        col[3] ^= all ^ xtime(a3 ^ a0);
    }
}

void ecall_aes128_encrypt(const ecall_aes128_t *ctx, uint8_t block[16])
{
    add_round_key(block, ctx->round_keys[0]);
    for (int r = 1; r < 10; r++) {
        sub_shift(block);
        mix_columns(block);
        add_round_key(block, ctx->round_keys[r]);
    }
    sub_shift(block);
    add_round_key(block, ctx->round_keys[10]);
}
