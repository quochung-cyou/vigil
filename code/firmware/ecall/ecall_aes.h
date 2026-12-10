/* AES-128 block encryption, FIPS 197 (encryption only: CCM never decrypts a block). */
#ifndef ECALL_AES_H
#define ECALL_AES_H

#include <stdint.h>

typedef struct {
    uint8_t round_keys[11][16];
} ecall_aes128_t;

/* Expand `key` into the 11 round keys (FIPS 197 section 5.2). */
void ecall_aes128_init(ecall_aes128_t *ctx, const uint8_t key[16]);

/* Encrypt one block in place (FIPS 197 section 5.1). */
void ecall_aes128_encrypt(const ecall_aes128_t *ctx, uint8_t block[16]);

#endif
