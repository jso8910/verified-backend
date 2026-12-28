/* Long functions requiring forward and backward branches over >1 KiB, >64 KiB, and >300 KiB. */
#include "runtime.h"

/* Volatile read-modify-write prevents collapsing/merging; unique constants avoid ICF.
 * A branch after every 64 statements keeps blocks small, because compilers need minutes for one
 * huge block. */
#define S1(p, c) do { \
    uint32_t t_ = *(p) + (uint32_t)(c); \
    *(p) = t_ ^ (t_ >> 7); \
} while (0)

#define S4(p, c) \
    S1(p, (c) + 0); S1(p, (c) + 1); S1(p, (c) + 2); S1(p, (c) + 3)

#define S16(p, c) \
    S4(p, (c) + 0); S4(p, (c) + 4); S4(p, (c) + 8); S4(p, (c) + 12)

#define S64(p, c) \
    S16(p, (c) + 0); S16(p, (c) + 16); S16(p, (c) + 32); S16(p, (c) + 48); \
    if (*(p) == (c)) goto done

#define S256(p, c) \
    S64(p, (c) + 0); S64(p, (c) + 64); S64(p, (c) + 128); S64(p, (c) + 192)

#define S1024(p, c) \
    S256(p, (c) + 0); S256(p, (c) + 256); S256(p, (c) + 512); S256(p, (c) + 768)

#define S4096(p, c) \
    S1024(p, (c) + 0); S1024(p, (c) + 1024); S1024(p, (c) + 2048); S1024(p, (c) + 3072)

#define S16384(p, c) \
    S4096(p, (c) + 0); S4096(p, (c) + 4096); S4096(p, (c) + 8192); S4096(p, (c) + 12288)

#define DEF_LONG_BRANCH(name, BODY) \
    static VB_NOINLINE uint32_t name(uint32_t seed, uint32_t limit) { \
        volatile uint32_t acc = seed; \
        volatile uint32_t *p = &acc; \
        uint32_t i = 0u; \
    top: \
        if (i >= limit) { \
            goto done; \
        } \
        if (i == 0u) { \
            BODY \
        } \
        i++; \
        goto top; \
    done: \
        return acc; \
    }

/* 256 stmts (~5 KiB -> >1 KiB) */
DEF_LONG_BRANCH(over_1k, S256(p, 1);)

/* 5120 stmts (~100 KiB -> >64 KiB) */
DEF_LONG_BRANCH(over_64k, S4096(p, 1); S1024(p, 4097);)

/* 20480 stmts (~400 KiB -> >300 KiB) */
DEF_LONG_BRANCH(over_300k, S16384(p, 1); S4096(p, 16385);)

int main(void) {
    uint32_t h = 0u;
    uint32_t limit = vb_u32(2u);

    vb_hash_u32(&h, over_1k(vb_u32(0x11111111u), vb_u32(0u)));
    vb_hash_u32(&h, over_1k(vb_u32(0x11111111u), limit));

    vb_hash_u32(&h, over_64k(vb_u32(0x22222222u), vb_u32(0u)));
    vb_hash_u32(&h, over_64k(vb_u32(0x22222222u), limit));

    vb_hash_u32(&h, over_300k(vb_u32(0x33333333u), vb_u32(0u)));
    vb_hash_u32(&h, over_300k(vb_u32(0x33333333u), limit));

    vb_hex32_nl(h);
    return 0;
}
