/* Bit-fields of 33 to 55 bits that share their 64 bits with other members. Clang
   then loads and stores integers of 40, 48 or 56 bits. */
#include "runtime.h"

#define TEST(NAME, TYPE, WIDTH, CHARS)                                         \
    typedef struct {                                                           \
        TYPE field : WIDTH;                                                    \
        char others[CHARS];                                                    \
    } NAME;                                                                    \
    static VB_NOINLINE void set_##NAME(NAME *p, TYPE value) {                  \
        p->field = value;                                                      \
    }                                                                          \
    static VB_NOINLINE TYPE get_##NAME(const NAME *p) { return p->field; }     \
    static void test_##NAME(uint32_t *hash, uint32_t *state) {                 \
        NAME s;                                                                \
        for (int i = 0; i < CHARS; i++) {                                      \
            s.others[i] = (char)(0x35 + i);                                    \
        }                                                                      \
        for (int i = 0; i < 4; i++) {                                          \
            uint64_t value = (uint64_t)vb_rng_next(state) << 32;               \
            set_##NAME(vb_ptr(&s), (TYPE)(value | vb_rng_next(state)));        \
            vb_hash_u64(hash, (uint64_t)get_##NAME(vb_ptr(&s)));               \
        }                                                                      \
        for (int i = 0; i < CHARS; i++) {                                      \
            vb_hash_u32(hash, (uint32_t)s.others[i]);                          \
        }                                                                      \
    }

#define BOTH(F, WIDTH, CHARS)                                                  \
    F(s##WIDTH##_##CHARS, int64_t, WIDTH, CHARS)                               \
    F(u##WIDTH##_##CHARS, uint64_t, WIDTH, CHARS)
#define WIDTHS(F, W) BOTH(F, W, 1) BOTH(F, W, 2) BOTH(F, W, 3)
#define ALL(F)                                                                 \
    WIDTHS(F, 33) WIDTHS(F, 34) WIDTHS(F, 35) WIDTHS(F, 36) WIDTHS(F, 37)      \
    WIDTHS(F, 38) WIDTHS(F, 39) WIDTHS(F, 40) WIDTHS(F, 41) WIDTHS(F, 42)      \
    WIDTHS(F, 43) WIDTHS(F, 44) WIDTHS(F, 45) WIDTHS(F, 46) WIDTHS(F, 47)      \
    WIDTHS(F, 48) WIDTHS(F, 49) WIDTHS(F, 50) WIDTHS(F, 51) WIDTHS(F, 52)      \
    WIDTHS(F, 53) WIDTHS(F, 54) WIDTHS(F, 55)
ALL(TEST)

int main(void) {
    uint32_t state = 11;
#define RUN(NAME, TYPE, WIDTH, CHARS)                                          \
    {                                                                          \
        uint32_t hash = 0;                                                     \
        test_##NAME(&hash, &state);                                            \
        vb_hex32_nl(hash);                                                     \
    }
    ALL(RUN)
    return 0;
}
