/*
 * CCM tag generation, NIST SP 800-38C (May 2004, updated July 2007),
 * Appendix A, for an empty payload:
 *
 *   B0 = flags | N | Q, flags = 64*Adata + 8*((t-2)/2) + (q-1), t = 4, q = 15 - 13 = 2, Q = 0
 *   then the associated data: a two-byte length, the data, zero padding to 16 bytes
 *   T  = MSB_t(CBC-MAC of B0, B1, ...)
 *   tag = T xor MSB_t(E(K, A0)), A0 = (q-1) | N | 0x0000
 */
#include "ecall_ccm.h"

#include <string.h>

#include "ecall_aes.h"

#define TAG ECALL_CCM_TAG_BYTES
#define Q_BYTES (15 - ECALL_CCM_NONCE_BYTES)

void ecall_ccm_tag(const uint8_t key[16], const uint8_t nonce[ECALL_CCM_NONCE_BYTES], const uint8_t *aad,
                   size_t aad_len, uint8_t tag[TAG])
{
    ecall_aes128_t aes;
    ecall_aes128_init(&aes, key);

    uint8_t x[16];
    x[0] = (uint8_t)((aad_len ? 0x40 : 0x00) | (((TAG - 2) / 2) << 3) | (Q_BYTES - 1));
    memcpy(x + 1, nonce, ECALL_CCM_NONCE_BYTES);
    memset(x + 1 + ECALL_CCM_NONCE_BYTES, 0, Q_BYTES); /* payload length 0 */
    ecall_aes128_encrypt(&aes, x);

    if (aad_len) {
        /* The length, then the data, in 16-byte blocks; the last one zero-padded. */
        uint8_t block[16];
        size_t used = 2, i = 0;
        memset(block, 0, sizeof block);
        block[0] = (uint8_t)(aad_len >> 8);
        block[1] = (uint8_t)aad_len;
        while (i < aad_len) {
            block[used++] = aad[i++];
            if (used == 16) {
                for (int j = 0; j < 16; j++)
                    x[j] ^= block[j];
                ecall_aes128_encrypt(&aes, x);
                memset(block, 0, sizeof block);
                used = 0;
            }
        }
        if (used) {
            for (int j = 0; j < 16; j++)
                x[j] ^= block[j];
            ecall_aes128_encrypt(&aes, x);
        }
    }

    uint8_t s0[16];
    s0[0] = (uint8_t)(Q_BYTES - 1);
    memcpy(s0 + 1, nonce, ECALL_CCM_NONCE_BYTES);
    memset(s0 + 1 + ECALL_CCM_NONCE_BYTES, 0, Q_BYTES);
    ecall_aes128_encrypt(&aes, s0);
    for (int j = 0; j < TAG; j++)
        tag[j] = x[j] ^ s0[j];
}
