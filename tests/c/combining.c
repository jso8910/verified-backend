/* What LLVM's combining rules change: loads of which only a part is used,
   operations with constants, and chains of shifts, masks and additions. */
#include "runtime.h"

/* The lowest part of a larger number in memory. */
#define PART(name, whole, part)                                                \
    static VB_NOINLINE uint32_t name(const whole *p) {                         \
        return (uint32_t)(part)*p;                                             \
    }
PART(low_u8_of_u16, uint16_t, uint8_t)
PART(low_s8_of_u16, uint16_t, int8_t)
PART(low_u8_of_u32, uint32_t, uint8_t)
PART(low_s8_of_u32, uint32_t, int8_t)
PART(low_u16_of_u32, uint32_t, uint16_t)
PART(low_s16_of_u32, uint32_t, int16_t)
PART(low_u8_of_u64, uint64_t, uint8_t)
PART(low_s16_of_u64, uint64_t, int16_t)
PART(low_u32_of_u64, uint64_t, uint32_t)

static VB_NOINLINE uint32_t other_parts(const uint32_t *p) {
    return (p[0] >> 24) + (p[0] >> 8 & 255) + (p[0] & 0x7fff);
}

static VB_NOINLINE uint32_t bytes_little(const uint8_t *p) {
    return p[0] | p[1] << 8 | p[2] << 16 | (uint32_t)p[3] << 24;
}

static VB_NOINLINE uint32_t bytes_big(const uint8_t *p) {
    return p[3] | p[2] << 8 | p[1] << 16 | (uint32_t)p[0] << 24;
}

/* Division and multiplication by a constant. */
#define ARITHMETIC(type, constant)                                             \
    {                                                                          \
        type x = (type)value;                                                  \
        vb_hash_u64(hash, (uint64_t)(type)(x / constant));                     \
        vb_hash_u64(hash, (uint64_t)(type)(x % constant));                     \
        vb_hash_u64(hash, (uint64_t)(type)((uint64_t)x * constant));           \
    }
#define FUNCTION(name, type)                                                   \
    static VB_NOINLINE void name(uint32_t *hash, uint64_t value) {             \
        ARITHMETIC(type, 3)                                                    \
        ARITHMETIC(type, 7)                                                    \
        ARITHMETIC(type, 10)                                                   \
        ARITHMETIC(type, 16)                                                   \
        ARITHMETIC(type, 100)                                                  \
    }
FUNCTION(with_u8, uint8_t)
FUNCTION(with_s8, int8_t)
FUNCTION(with_u16, uint16_t)
FUNCTION(with_s16, int16_t)
FUNCTION(with_u32, uint32_t)
FUNCTION(with_s32, int32_t)
FUNCTION(with_u64, uint64_t)
FUNCTION(with_s64, int64_t)

static VB_NOINLINE uint32_t chains(uint32_t a, uint32_t b) {
    uint32_t h = (a << 3 << 5) ^ (a >> 7 >> 9);
    h += (uint32_t)(int32_t)(int8_t)(a << 24 >> 24);
    h ^= ((a & 0xff00) | (b & 0xff00)) + ((a ^ b) & a);
    h += (a << 11 | a >> 21) ^ (a << 5 | b >> 27);
    h ^= (a + 40 + b + 2) - (b - 7);
    h += (uint32_t)-(int32_t)(a - b) + ~(b ^ 0xffffffff);
    h ^= (a > b ? a : b) - ((int32_t)a < (int32_t)b ? a : b);
    return h + (uint32_t)((a & 1) != 0) + (uint32_t)!(a > b);
}

int main(void) {
    uint32_t state = 0x2468ace1;
    uint32_t hash = 0;
    for (int i = 0; i < 40; i++) {
        uint32_t a = vb_rng_next(&state), b = vb_rng_next(&state);
        /* Small numbers and those near the limits too. */
        if (i % 4 == 1) {
            a >>= 24;
        } else if (i % 4 == 2) {
            a |= 0xffffff00;
        }
        uint64_t both = (uint64_t)b << 32 | a;
        uint16_t half = (uint16_t)a;
        vb_hash_u32(&hash, low_u8_of_u16(&half));
        vb_hash_u32(&hash, low_s8_of_u16(&half));
        vb_hash_u32(&hash, low_u8_of_u32(&a));
        vb_hash_u32(&hash, low_s8_of_u32(&a));
        vb_hash_u32(&hash, low_u16_of_u32(&a));
        vb_hash_u32(&hash, low_s16_of_u32(&a));
        vb_hash_u32(&hash, low_u8_of_u64(&both));
        vb_hash_u32(&hash, low_s16_of_u64(&both));
        vb_hash_u32(&hash, low_u32_of_u64(&both));
        vb_hash_u32(&hash, other_parts(&a));
        vb_hex32_nl(hash);

        uint8_t bytes[4] = {(uint8_t)a, (uint8_t)b, (uint8_t)(a >> 9), 200};
        vb_hash_u32(&hash, bytes_little(bytes));
        vb_hash_u32(&hash, bytes_big(bytes));
        vb_hash_u32(&hash, chains(a, b));
        vb_hash_u32(&hash, chains(b, b));
        vb_hex32_nl(hash);

        with_u8(&hash, both);
        with_s8(&hash, both);
        with_u16(&hash, both);
        with_s16(&hash, both);
        with_u32(&hash, both);
        with_s32(&hash, both);
        vb_hex32_nl(hash);
        with_u64(&hash, both);
        with_s64(&hash, both);
        vb_hex32_nl(hash);
    }
    return 0;
}
