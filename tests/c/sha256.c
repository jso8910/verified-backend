/* SHA-256 (FIPS 180-4) using explicit big-endian byte decoding. */
#include "runtime.h"

static const uint32_t s_k[64] = {
    0x428a2f98u, 0x71374491u, 0xb5c0fbcfu, 0xe9b5dba5u,
    0x3956c25bu, 0x59f111f1u, 0x923f82a4u, 0xab1c5ed5u,
    0xd807aa98u, 0x12835b01u, 0x243185beu, 0x550c7dc3u,
    0x72be5d74u, 0x80deb1feu, 0x9bdc06a7u, 0xc19bf174u,
    0xe49b69c1u, 0xefbe4786u, 0x0fc19dc6u, 0x240ca1ccu,
    0x2de92c6fu, 0x4a7484aau, 0x5cb0a9dcu, 0x76f988dau,
    0x983e5152u, 0xa831c66du, 0xb00327c8u, 0xbf597fc7u,
    0xc6e00bf3u, 0xd5a79147u, 0x06ca6351u, 0x14292967u,
    0x27b70a85u, 0x2e1b2138u, 0x4d2c6dfcu, 0x53380d13u,
    0x650a7354u, 0x766a0abbu, 0x81c2c92eu, 0x92722c85u,
    0xa2bfe8a1u, 0xa81a664bu, 0xc24b8b70u, 0xc76c51a3u,
    0xd192e819u, 0xd6990624u, 0xf40e3585u, 0x106aa070u,
    0x19a4c116u, 0x1e376c08u, 0x2748774cu, 0x34b0bcb5u,
    0x391c0cb3u, 0x4ed8aa4au, 0x5b9cca4fu, 0x682e6ff3u,
    0x748f82eeu, 0x78a5636fu, 0x84c87814u, 0x8cc70208u,
    0x90befffau, 0xa4506cebu, 0xbef9a3f7u, 0xc67178f2u,
};

static uint32_t load_be32(const uint8_t *p) {
    return ((uint32_t)p[0] << 24) |
           ((uint32_t)p[1] << 16) |
           ((uint32_t)p[2] << 8) |
           (uint32_t)p[3];
}

static void store_be64(uint8_t *p, uint64_t v) {
    for (int i = 7; i >= 0; i--) {
        p[i] = (uint8_t)(v & 0xffu);
        v >>= 8;
    }
}

static VB_NOINLINE void sha256_block(uint32_t state[8], const uint8_t block[64]) {
    uint32_t w[64];
    for (size_t i = 0; i < 16; i++) {
        w[i] = load_be32(block + i * 4u);
    }
    for (size_t i = 16; i < 64; i++) {
        uint32_t s0 = vb_rotr32(w[i - 15], 7) ^ vb_rotr32(w[i - 15], 18) ^ (w[i - 15] >> 3);
        uint32_t s1 = vb_rotr32(w[i - 2], 17) ^ vb_rotr32(w[i - 2], 19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }

    uint32_t a = state[0], b = state[1], c = state[2], d = state[3];
    uint32_t e = state[4], f = state[5], g = state[6], h = state[7];

    for (size_t i = 0; i < 64; i++) {
        uint32_t S1 = vb_rotr32(e, 6) ^ vb_rotr32(e, 11) ^ vb_rotr32(e, 25);
        uint32_t ch = (e & f) ^ ((~e) & g);
        uint32_t t1 = h + S1 + ch + s_k[i] + w[i];
        uint32_t S0 = vb_rotr32(a, 2) ^ vb_rotr32(a, 13) ^ vb_rotr32(a, 22);
        uint32_t maj = (a & b) ^ (a & c) ^ (b & c);
        uint32_t t2 = S0 + maj;

        h = g;
        g = f;
        f = e;
        e = d + t1;
        d = c;
        c = b;
        b = a;
        a = t1 + t2;
    }

    state[0] += a; state[1] += b; state[2] += c; state[3] += d;
    state[4] += e; state[5] += f; state[6] += g; state[7] += h;
}

static VB_NOINLINE void sha256_hash(const uint8_t *msg, size_t len, uint32_t out[8]) {
    out[0] = 0x6a09e667u; out[1] = 0xbb67ae85u;
    out[2] = 0x3c6ef372u; out[3] = 0xa54ff53au;
    out[4] = 0x510e527fu; out[5] = 0x9b05688cu;
    out[6] = 0x1f83d9abu; out[7] = 0x5be0cd19u;

    size_t pos = 0;
    while (len - pos >= 64u) {
        sha256_block(out, msg + pos);
        pos += 64u;
    }

    uint8_t tail[64];
    memset(tail, 0, sizeof tail);
    size_t rem = len - pos;
    if (rem > 0u) {
        memcpy(tail, msg + pos, rem);
    }
    tail[rem] = 0x80u;
    if (rem > 55u) {
        sha256_block(out, tail);
        memset(tail, 0, sizeof tail);
    }
    store_be64(tail + 56u, (uint64_t)len * 8ull);
    sha256_block(out, tail);
}

static void print_digest(const uint8_t *msg, size_t len) {
    uint32_t d[8];
    sha256_hash(msg, len, d);
    for (size_t i = 0; i < 8; i++) {
        vb_hex32(d[i]);
    }
    vb_putc('\n');
}

int main(void) {
    static const char m1[] = "";
    static const char m2[] = "abc";
    static const char m3[] = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    uint8_t m4[128];
    uint32_t rng = vb_u32(0x20261228u);
    for (size_t i = 0; i < sizeof m4; i++) {
        m4[i] = (uint8_t)vb_rng_next(&rng);
    }

    print_digest((const uint8_t *)vb_ptr((void *)m1), 0u);
    print_digest((const uint8_t *)vb_ptr((void *)m2), vb_u32(3u));
    print_digest((const uint8_t *)vb_ptr((void *)m3), vb_u32(56u));
    print_digest(m4, vb_u32((uint32_t)sizeof m4));
    return 0;
}
