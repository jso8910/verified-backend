/* Deep recursion, mutual recursion, and bounded tree recursion. */
#include "runtime.h"

static uint32_t rec_b(uint32_t n, uint32_t acc);
static uint32_t rec_c(uint32_t n, uint32_t acc);

static VB_NOINLINE uint32_t deep_sum(uint32_t n, uint32_t seed) {
    uint32_t local[4];
    local[0] = n;
    local[1] = seed ^ (n * 3u);
    local[2] = vb_rotl32(seed, n);
    local[3] = n + seed;
    if (n == 0u) {
        return local[1] ^ local[2];
    }
    uint32_t sub = deep_sum(n - 1u, vb_rotl32(seed ^ n, 3));
    return sub ^ local[0] ^ local[1] ^ local[2] ^ local[3];
}

static VB_NOINLINE uint32_t deep_tiny(uint32_t n, uint32_t acc) {
    if (n == 0u) {
        return acc;
    }
    uint32_t r = deep_tiny(n - 1u, acc + n);
    return r ^ (n << 1);
}

static VB_NOINLINE uint32_t rec_a(uint32_t n, uint32_t acc) {
    if (n == 0u) {
        return acc ^ 0x11u;
    }
    uint32_t t = acc + n;
    return rec_b(n - 1u, t ^ 0x5au) + (n & 3u);
}

static VB_NOINLINE uint32_t rec_b(uint32_t n, uint32_t acc) {
    if (n == 0u) {
        return acc ^ 0x22u;
    }
    uint32_t t = vb_rotl32(acc, 1) ^ n;
    return rec_c(n - 1u, t) + 1u;
}

static VB_NOINLINE uint32_t rec_c(uint32_t n, uint32_t acc) {
    if (n == 0u) {
        return acc ^ 0x33u;
    }
    uint32_t t = acc ^ (n << 2);
    return rec_a(n - 1u, t) ^ n;
}

static VB_NOINLINE uint32_t fib(uint32_t n) {
    if (n <= 1u) {
        return n;
    }
    return fib(n - 1u) + fib(n - 2u);
}

int main(void) {
    uint32_t h = 0x42424242u;

    /* Moderate frame (~32-64 B) * 200 <= ~13 KiB stack. */
    vb_hash_u32(&h, deep_sum(vb_u32(200u), vb_u32(0x13579bdfu)));
    /* Tiny frame * 800 <= ~50 KiB stack. */
    vb_hash_u32(&h, deep_tiny(vb_u32(800u), vb_u32(7u)));
    /* 3-way mutual recursion, depth 180. */
    vb_hash_u32(&h, rec_a(vb_u32(180u), vb_u32(0x1234u)));
    vb_hash_u32(&h, rec_b(vb_u32(179u), vb_u32(0x5678u)));
    vb_hash_u32(&h, rec_c(vb_u32(178u), vb_u32(0x9abcu)));
    /* Tree recursion: fib(14) = 377 (1219 calls total). */
    vb_hash_u32(&h, fib(vb_u32(14u)));

    vb_hex32_nl(h);
    return 0;
}
