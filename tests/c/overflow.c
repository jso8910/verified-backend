/* Products that may overflow. Clang finds that out from the upper half of the
 * product, which has 128 bits for 64-bit operands. */
#include "runtime.h"

/* Prints whether the product overflows, and what remains of it. */
#define MULTIPLY(NAME, A, B, RESULT)                                           \
    static VB_NOINLINE void NAME(A a, B b) {                                   \
        RESULT product;                                                        \
        vb_putc(__builtin_mul_overflow(a, b, &product) ? 'o' : '-');           \
        vb_hex64((uint64_t)product);                                           \
    }

MULTIPLY(u64, uint64_t, uint64_t, uint64_t)
MULTIPLY(s64, int64_t, int64_t, int64_t)
MULTIPLY(u32, uint32_t, uint32_t, uint32_t)
MULTIPLY(s32, int32_t, int32_t, int32_t)
MULTIPLY(u16, uint16_t, uint16_t, uint16_t)
MULTIPLY(s8, int8_t, int8_t, int8_t)
/* Clang calculates these with more bits than any operand has. */
MULTIPLY(mixed_to_u64, uint32_t, int64_t, uint64_t)
MULTIPLY(mixed_to_s64, uint64_t, int64_t, int64_t)
MULTIPLY(mixed_to_u32, int32_t, uint32_t, uint32_t)

/* With a constant, LLVM can choose other operations. */
static VB_NOINLINE void by_constants(uint64_t a) {
    uint64_t u;
    int64_t s;
    vb_putc(__builtin_mul_overflow(a, 10u, &u) ? 'o' : '-');
    vb_hex64(u);
    vb_putc(__builtin_mul_overflow((int64_t)a, -7, &s) ? 'o' : '-');
    vb_hex64((uint64_t)s);
}

int main(void) {
    /* The limits of each type, their neighbors, and values around the square
     * root of the limits. */
    static const uint64_t values[] = {
        0,
        1,
        2,
        3,
        0x7f,
        0xff,
        0xffff,
        0x10000,
        0xb504,
        0x7fffffff,
        0x80000000,
        0xb504f333,
        0xb504f334,
        0xffffffff,
        0x100000000,
        0x100000001,
        0x7fffffffffffffff,
        0x8000000000000000,
        0x8000000000000001,
        0xffffffff00000000,
        0xffffffff80000000,
        0xffffffff4afb0ccc,
        0xffffffffffff0000,
        0xfffffffffffffffe,
        0xffffffffffffffff,
        0x0123456789abcdef,
        0xfedcba9876543210,
    };
    for (size_t i = 0; i < VB_ARRAY_LEN(values); i++) {
        by_constants(values[i]);
        vb_putc('\n');
        for (size_t j = 0; j < VB_ARRAY_LEN(values); j++) {
            uint64_t a = values[i], b = values[j];
            u64(a, b);
            s64((int64_t)a, (int64_t)b);
            u32((uint32_t)a, (uint32_t)b);
            s32((int32_t)a, (int32_t)b);
            u16((uint16_t)a, (uint16_t)b);
            s8((int8_t)a, (int8_t)b);
            mixed_to_u64((uint32_t)a, (int64_t)b);
            mixed_to_s64(a, (int64_t)b);
            mixed_to_u32((int32_t)a, (uint32_t)b);
            vb_putc('\n');
        }
    }
    return 0;
}
