/* Bit-fields in packed structures. Clang loads and stores all neighboring ones
   at once, as one integer of up to 16 bytes. */
#include "runtime.h"

/* All fields together have 64 + 8 * BYTES bits. */
#define TEST(BYTES)                                                            \
    typedef struct __attribute__((packed)) {                                   \
        uint8_t before;                                                        \
        uint32_t a : 18, b : 1, c : 24;                                        \
        int32_t d : 15;                                                        \
        uint64_t e : 6 + 8 * BYTES;                                            \
        uint8_t after;                                                         \
    } fields_##BYTES;                                                          \
    _Static_assert(sizeof(fields_##BYTES) == 10 + BYTES, "size");              \
    static VB_NOINLINE void set_##BYTES(fields_##BYTES *p, uint32_t c,         \
                                        int32_t d, uint64_t e) {               \
        p->c = c;                                                              \
        p->d = d;                                                              \
        p->e = e;                                                              \
    }                                                                          \
    static VB_NOINLINE void set_one_##BYTES(fields_##BYTES *p) {               \
        p->c = 0x98765;                                                        \
    }                                                                          \
    static VB_NOINLINE uint64_t sum_##BYTES(const fields_##BYTES *p) {         \
        return p->a + p->b + p->c + (uint64_t)p->d + p->e;                     \
    }                                                                          \
    static void test_##BYTES(uint32_t *hash, uint32_t *state) {                \
        fields_##BYTES array[2];                                               \
        memset(array, 0, sizeof array);                                        \
        for (int i = 0; i < 4; i++) {                                          \
            fields_##BYTES *p = vb_ptr(&array[i % 2]);                         \
            p->before = p->after = 0xa5;                                       \
            p->a = vb_rng_next(state);                                         \
            p->b = vb_rng_next(state);                                         \
            uint32_t c = vb_rng_next(state), d = vb_rng_next(state);           \
            uint64_t e = vb_u64(0x123456789abcdefull) * vb_rng_next(state);    \
            set_##BYTES(p, c, (int32_t)d, e);                                  \
            vb_hash_u64(hash, sum_##BYTES(p));                                 \
            set_one_##BYTES(p);                                                \
            vb_hash_u32(hash, p->a);                                           \
            vb_hash_u32(hash, p->b);                                           \
            vb_hash_u32(hash, p->c);                                           \
            vb_hash_u32(hash, (uint32_t)p->d);                                 \
            vb_hash_u64(hash, p->e);                                           \
            vb_hash_u32(hash, p->before * 256u + p->after);                    \
        }                                                                      \
    }
/* Up to 128 bits in all. A field of type uint64_t can have 64. */
#define ALL(F) F(0) F(1) F(2) F(3) F(4) F(5) F(6) F(7)
ALL(TEST)

/* An extension from two words to four. */
static VB_NOINLINE unsigned _BitInt(128) widen(const uint64_t *p) {
    return *p;
}
static VB_NOINLINE _BitInt(128) widen_signed(const int64_t *p) {
    return *p;
}

int main(void) {
    uint32_t state = 7;
#define RUN(BYTES)                                                             \
    {                                                                          \
        uint32_t hash = 0;                                                     \
        test_##BYTES(&hash, &state);                                           \
        vb_hex32_nl(hash);                                                     \
    }
    ALL(RUN)
    uint64_t value = 0xfedcba9876543210ull;
    int64_t same = (int64_t)value;
    vb_hex32_nl((uint32_t)(widen(vb_ptr(&value)) >> 60));
    vb_hex32_nl((uint32_t)(widen_signed(vb_ptr(&same)) >> 60));
    return 0;
}
