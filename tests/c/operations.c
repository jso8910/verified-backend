/* Operations on whole numbers that some ISAs have a single instruction for.
   Clang makes the special ones of LLVM from these. */
#include "runtime.h"

#define UNARY(name, type, expression)                                          \
    static VB_NOINLINE uint32_t name(type a) { return (uint32_t)(expression); }
#define BINARY(name, type, expression)                                         \
    static VB_NOINLINE uint32_t name(type a, type b) {                         \
        return (uint32_t)(expression);                                         \
    }

BINARY(rotate_left, uint32_t, a << (b & 31) | a >> (-b & 31))
BINARY(rotate_right, uint32_t, a >> (b & 31) | a << (-b & 31))
UNARY(rotate_left_by_7, uint32_t, a << 7 | a >> 25)
UNARY(rotate_right_by_8, uint32_t, a >> 8 | a << 24)
BINARY(joined_shift, uint32_t, a << 5 | b >> 27)

UNARY(count_ones, uint32_t, __builtin_popcount(a))
UNARY(leading_zeros, uint32_t, a ? __builtin_clz(a) : 32)
UNARY(trailing_zeros, uint32_t, a ? __builtin_ctz(a) : 32)
UNARY(first_one, uint32_t, __builtin_ffs((int32_t)a))
UNARY(leading_sign_bits, int32_t, __builtin_clrsb(a))
UNARY(swapped_bytes, uint32_t, __builtin_bswap32(a))
UNARY(swapped_bytes_16, uint32_t, __builtin_bswap16((uint16_t)a))
UNARY(parity, uint32_t, __builtin_parity(a))

UNARY(leading_zeros_64, uint64_t, a ? __builtin_clzll(a) : 64)
UNARY(trailing_zeros_64, uint64_t, a ? __builtin_ctzll(a) : 64)
UNARY(count_ones_64, uint64_t, __builtin_popcountll(a))

BINARY(min_signed, int32_t, a < b ? a : b)
BINARY(max_signed, int32_t, a > b ? a : b)
BINARY(min_unsigned, uint32_t, a < b ? a : b)
BINARY(max_unsigned, uint32_t, a > b ? a : b)
BINARY(min_signed_8, int8_t, a < b ? a : b)
BINARY(max_unsigned_16, uint16_t, a > b ? a : b)
/* The negative of the smallest number has no meaning in C. */
UNARY(absolute, int32_t, a == INT32_MIN ? 0 : a < 0 ? -a : a)
BINARY(difference_unsigned, uint32_t, a > b ? a - b : b - a)
BINARY(compare_signed, int32_t, (a > b) - (a < b))
BINARY(compare_unsigned, uint32_t, (a > b) - (a < b))

BINARY(average_down, uint32_t, ((uint64_t)a + b) >> 1)
BINARY(average_up, uint32_t, ((uint64_t)a + b + 1) >> 1)
BINARY(average_down_signed, int32_t, ((int64_t)a + b) >> 1)
BINARY(average_up_signed, int32_t, ((int64_t)a + b + 1) >> 1)
BINARY(add_saturating, uint32_t, a + b < a ? UINT32_MAX : a + b)
BINARY(subtract_saturating, uint32_t, a > b ? a - b : 0)
#define CLAMPED(sum)                                                           \
    ((sum) < INT32_MIN ? INT32_MIN : (sum) > INT32_MAX ? INT32_MAX : (sum))
BINARY(add_saturating_signed, int32_t, CLAMPED((int64_t)a + b))
BINARY(subtract_saturating_signed, int32_t, CLAMPED((int64_t)a - b))

UNARY(bits_3_to_6, uint32_t, a >> 3 & 15)
UNARY(signed_bits_3_to_6, int32_t, (int32_t)((uint32_t)a << 25) >> 28)

static const uint32_t special[] = {
    0, 1, 2, 7, 31, 32, 33, 0x7fffffff, 0x80000000, 0x80000001, 0xffffffff,
};

static void test(uint32_t *hash, uint32_t a, uint32_t b) {
    int32_t sa = (int32_t)a, sb = (int32_t)b;
    uint64_t both = (uint64_t)a << 32 | b;
#define ADD(value) vb_hash_u32(hash, value)
    ADD(rotate_left(a, b));
    ADD(rotate_right(a, b));
    ADD(rotate_left_by_7(a));
    ADD(rotate_right_by_8(a));
    ADD(joined_shift(a, b));
    ADD(count_ones(a));
    ADD(leading_zeros(a));
    ADD(trailing_zeros(a));
    ADD(first_one(a));
    ADD(leading_sign_bits(sa));
    ADD(swapped_bytes(a));
    ADD(swapped_bytes_16(a));
    ADD(parity(a));
    ADD(leading_zeros_64(both));
    ADD(trailing_zeros_64(both));
    ADD(count_ones_64(both));
    vb_hex32_nl(*hash);
    ADD(min_signed(sa, sb));
    ADD(max_signed(sa, sb));
    ADD(min_unsigned(a, b));
    ADD(max_unsigned(a, b));
    ADD(min_signed_8((int8_t)a, (int8_t)b));
    ADD(max_unsigned_16((uint16_t)a, (uint16_t)b));
    ADD(absolute(sa));
    ADD(difference_unsigned(a, b));
    ADD(compare_signed(sa, sb));
    ADD(compare_unsigned(a, b));
    vb_hex32_nl(*hash);
    ADD(average_down(a, b));
    ADD(average_up(a, b));
    ADD(average_down_signed(sa, sb));
    ADD(average_up_signed(sa, sb));
    ADD(add_saturating(a, b));
    ADD(subtract_saturating(a, b));
    ADD(add_saturating_signed(sa, sb));
    ADD(subtract_saturating_signed(sa, sb));
    ADD(bits_3_to_6(a));
    ADD(signed_bits_3_to_6(sa));
    vb_hex32_nl(*hash);
}

int main(void) {
    uint32_t state = 0x1357bdf9;
    uint32_t hash = 0;
    for (size_t i = 0; i < VB_ARRAY_LEN(special); i++) {
        for (size_t j = 0; j < VB_ARRAY_LEN(special); j++) {
            test(&hash, special[i], special[j]);
        }
    }
    for (int i = 0; i < 40; i++) {
        uint32_t a = vb_rng_next(&state);
        test(&hash, a, vb_rng_next(&state));
    }
    return 0;
}
