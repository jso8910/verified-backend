/* Encrypts and decrypts messages with ChaCha20 and Poly1305, with Monocypher. First the
   test vector of RFC 8439, section 2.8.2, then a longer conversation. */
#include "../c/runtime.h"

#include <monocypher.h>

#define REPEATS 240
#define LONGEST 1024

static const uint8_t nonce[12] = {7, 0, 0, 0, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47};
static const uint8_t header[12] = {0x50, 0x51, 0x52, 0x53, 0xc0, 0xc1,
                                   0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7};
static const char text[] = "Ladies and Gentlemen of the class of '99: If I could offer you only "
                           "one tip for the future, sunscreen would be it.";
static const uint8_t right_cipher[] = {
    0xd3, 0x1a, 0x8d, 0x34, 0x64, 0x8e, 0x60, 0xdb, 0x7b, 0x86, 0xaf, 0xbc, 0x53, 0xef, 0x7e, 0xc2,
    0xa4, 0xad, 0xed, 0x51, 0x29, 0x6e, 0x08, 0xfe, 0xa9, 0xe2, 0xb5, 0xa7, 0x36, 0xee, 0x62, 0xd6,
    0x3d, 0xbe, 0xa4, 0x5e, 0x8c, 0xa9, 0x67, 0x12, 0x82, 0xfa, 0xfb, 0x69, 0xda, 0x92, 0x72, 0x8b,
    0x1a, 0x71, 0xde, 0x0a, 0x9e, 0x06, 0x0b, 0x29, 0x05, 0xd6, 0xa5, 0xb6, 0x7e, 0xcd, 0x3b, 0x36,
    0x92, 0xdd, 0xbd, 0x7f, 0x2d, 0x77, 0x8b, 0x8c, 0x98, 0x03, 0xae, 0xe3, 0x28, 0x09, 0x1b, 0x58,
    0xfa, 0xb3, 0x24, 0xe4, 0xfa, 0xd6, 0x75, 0x94, 0x55, 0x85, 0x80, 0x8b, 0x48, 0x31, 0xd7, 0xbc,
    0x3f, 0xf4, 0xde, 0xf0, 0x8e, 0x4b, 0x7a, 0x9d, 0xe5, 0x76, 0xd2, 0x65, 0x86, 0xce, 0xc6, 0x4b,
    0x61, 0x16,
};
static const uint8_t right_tag[16] = {0x1a, 0xe1, 0x0b, 0x59, 0x4f, 0x09, 0xe2, 0x6a,
                                      0x7e, 0x90, 0x2e, 0xcb, 0xd0, 0x60, 0x06, 0x91};

static uint8_t plain[LONGEST], cipher[LONGEST], decrypted[LONGEST];

int main(void) {
    uint8_t key[32], tag[16];
    for (size_t i = 0; i < sizeof key; i++) {
        key[i] = (uint8_t)(0x80 + i);
    }
    crypto_aead_ctx sender, receiver;
    crypto_aead_init_ietf(&sender, key, nonce);
    crypto_aead_init_ietf(&receiver, key, nonce);
    size_t size = sizeof text - 1;
    crypto_aead_write(&sender, cipher, tag, header, sizeof header, (const uint8_t *)text, size);
    if (size != sizeof right_cipher || memcmp(cipher, right_cipher, size) != 0 ||
        memcmp(tag, right_tag, sizeof tag) != 0) {
        return 1;
    }
    if (crypto_aead_read(&receiver, decrypted, tag, header, sizeof header, cipher, size) != 0 ||
        memcmp(decrypted, text, size) != 0) {
        return 2;
    }

    /* Messages of all lengths. Each one has a new key, which comes from the last one. */
    uint32_t hash = 1, random = 2463534242u;
    for (uint32_t i = 0; i < REPEATS; i++) {
        size = 1 + (vb_rng_next(&random) & (LONGEST - 1));
        for (size_t j = 0; j < size; j++) {
            plain[j] = (uint8_t)(i + 7 * j);
        }
        crypto_aead_write(&sender, cipher, tag, header, sizeof header, plain, size);
        for (size_t j = 0; j < sizeof tag; j++) {
            vb_hash_u32(&hash, tag[j]);
        }
        /* A message that somebody changed on the way is refused. */
        cipher[size / 2] ^= 4;
        if (crypto_aead_read(&receiver, decrypted, tag, header, sizeof header, cipher, size) == 0) {
            return 3;
        }
        cipher[size / 2] ^= 4;
        if (crypto_aead_read(&receiver, decrypted, tag, header, sizeof header, cipher, size) != 0 ||
            memcmp(decrypted, plain, size) != 0) {
            return 4;
        }
    }
    vb_hex32_nl(hash);
    return 0;
}
