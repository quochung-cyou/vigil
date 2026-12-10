/* AES-128-CCM authentication tag, NIST SP 800-38C, for a message with no payload. */
#ifndef ECALL_CCM_H
#define ECALL_CCM_H

#include <stddef.h>
#include <stdint.h>

#define ECALL_CCM_NONCE_BYTES 13
#define ECALL_CCM_TAG_BYTES 4

/*
 * The 4-byte tag over `aad` (associated data only, an empty payload), with a
 * 13-byte nonce: the CCM parameters of vigil-ecall frame.rs
 * (Ccm<Aes128, U4, U13>). aad_len must be below 0xFF00 (SP 800-38C A.2.2,
 * two-byte length encoding).
 */
void ecall_ccm_tag(const uint8_t key[16], const uint8_t nonce[ECALL_CCM_NONCE_BYTES], const uint8_t *aad,
                   size_t aad_len, uint8_t tag[ECALL_CCM_TAG_BYTES]);

#endif
