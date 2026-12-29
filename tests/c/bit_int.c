/* Integers of unusual widths, and operations on their bits. They go by pointer,
   because Clang's sanitizer for memory takes unused bits of arguments for a
   mistake. */
#include "runtime.h"

/* A width that is not a power of two cannot be split into halves. */
#define WIDTHS(F)                                                              \
    F(7) F(12) F(24) F(31) F(33) F(37) F(48) F(63) F(64) F(65) F(72) F(80)     \
    F(96) F(127) F(128)

#define FUNCTIONS(width)                                                       \
    typedef unsigned _BitInt(width) u##width;                                  \
    static VB_NOINLINE uint32_t ones_##width(const u##width *a) {              \
        return (uint32_t)__builtin_popcountg(*a);                              \
    }                                                                          \
    static VB_NOINLINE uint32_t leading_##width(const u##width *a) {           \
        return (uint32_t)__builtin_clzg(*a, width);                            \
    }                                                                          \
    static VB_NOINLINE uint32_t trailing_##width(const u##width *a) {          \
        return (uint32_t)__builtin_ctzg(*a, width);                            \
    }                                                                          \
    /* These assume that a is not 0. */                                        \
    static VB_NOINLINE uint32_t positions_##width(const u##width *a) {         \
        return (uint32_t)(__builtin_clzg(*a) * 256 + __builtin_ctzg(*a));      \
    }                                                                          \
    static VB_NOINLINE void reverse_##width(u##width *a) {                     \
        *a = __builtin_bitreverseg(*a);                                        \
    }                                                                          \
    static VB_NOINLINE void copy_##width(u##width *to, const u##width *from) { \
        *to = *from;                                                           \
    }                                                                          \
    static void test_##width(uint32_t *hash, const uint32_t *words) {          \
        u##width a = 0, b = 0;                                                 \
        for (unsigned i = 0; i < width; i++)                                   \
            a |= (u##width)((u##width)(words[i / 32] >> i % 32 & 1) << i);     \
        copy_##width(&b, &a);                                                  \
        vb_hash_u32(hash, a == b);                                             \
        vb_hash_u32(hash, ones_##width(&b));                                   \
        vb_hash_u32(hash, leading_##width(&b));                                \
        vb_hash_u32(hash, trailing_##width(&b));                               \
        if (b)                                                                 \
            vb_hash_u32(hash, positions_##width(&b));                          \
        reverse_##width(&b);                                                   \
        for (unsigned i = 0; i < width; i += 32)                               \
            vb_hash_u32(hash, (uint32_t)(b >> i));                             \
    }
WIDTHS(FUNCTIONS)

/* The number of bytes must be even. */
#define SWAPS(F) F(48) F(64) F(80) F(96) F(128)
#define SWAP(width)                                                            \
    static VB_NOINLINE void swap_##width(u##width *a) {                        \
        *a = __builtin_bswapg(*a);                                             \
    }
SWAPS(SWAP)

static const uint32_t special[] = {0, 1, 0x80, 0x80000000, 0xffffffff, 0x12345678};

int main(void) {
    uint32_t state = 5;
    for (unsigned round = 0; round < 60; round++) {
        uint32_t hash = 0, words[4];
        for (unsigned i = 0; i < 4; i++) {
            uint32_t random = vb_rng_next(&state);
            words[i] = random & 1 ? random : special[(random >> 8) % 6];
            /* One word that is not 0, or none. */
            if (round < 5)
                words[i] = i == round ? 0x00a00500 : 0;
        }
#define TEST(width) test_##width(&hash, words);
        WIDTHS(TEST)
#define TEST_SWAP(width)                                                       \
    {                                                                          \
        u##width a = 0;                                                        \
        for (unsigned i = 0; i < width; i += 16)                               \
            a |= (u##width)(words[i / 32] >> i % 32 & 0xffff) << i;            \
        swap_##width(&a);                                                      \
        for (unsigned i = 0; i < width; i += 32)                               \
            vb_hash_u32(&hash, (uint32_t)(a >> i));                            \
    }
        SWAPS(TEST_SWAP)
        vb_hex32_nl(hash);
    }
    return 0;
}
