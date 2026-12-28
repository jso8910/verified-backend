/* Shifts by constants and variables for 32-bit and 64-bit values.
 * Note: right-shifting negative signed integers is implementation-defined in
 * C17; Clang/LLVM defines it as arithmetic right shift on every target here. */
#include "runtime.h"

#define TEST_SHIFT32(h, u, s, k) do { \
    vb_hash_u32(&(h), (u) << (k)); \
    vb_hash_u32(&(h), (u) >> (k)); \
    vb_hash_u32(&(h), (uint32_t)((s) >> (k))); \
} while (0)

#define TEST_SHIFT64(h, u, s, k) do { \
    vb_hash_u64(&(h), (u) << (k)); \
    vb_hash_u64(&(h), (u) >> (k)); \
    vb_hash_u64(&(h), (uint64_t)((s) >> (k))); \
} while (0)

int main(void) {
    static const uint32_t u32v[] = {
        0x00000000u, 0x00000001u, 0x7fffffffu, 0x80000000u,
        0xdeadbeefu, 0x12345678u, 0xffffffffu
    };
    static const uint32_t s32_amt[] = {0u, 1u, 7u, 8u, 15u, 16u, 24u, 30u, 31u};
    static const uint64_t u64v[] = {
        0x0000000000000000ull, 0x0000000000000001ull, 0x0000000100000000ull,
        0x7fffffffffffffffull, 0x8000000000000000ull,
        0x0123456789abcdefull, 0xfedcba9876543210ull, 0xffffffffffffffffull
    };
    static const uint32_t s64_amt[] = {
        0u, 1u, 7u, 8u, 15u, 16u, 24u, 31u, 32u, 33u, 40u, 47u, 48u, 55u, 62u, 63u
    };

    uint32_t h = 0x2468ace0u;

    for (size_t i = 0; i < VB_ARRAY_LEN(u32v); i++) {
        uint32_t u = vb_u32(u32v[i]);
        int32_t s = vb_i32((int32_t)(u32v[i] & 0x7fffffffu) - (int32_t)(u32v[i] >> 31));
        if (i == 3) {
            s = INT32_MIN;
        } else if (i == 4) {
            s = -0x21524111;
        } else if (i == 6) {
            s = -1;
        }
        TEST_SHIFT32(h, u, s, 0);
        TEST_SHIFT32(h, u, s, 1);
        TEST_SHIFT32(h, u, s, 7);
        TEST_SHIFT32(h, u, s, 8);
        TEST_SHIFT32(h, u, s, 15);
        TEST_SHIFT32(h, u, s, 16);
        TEST_SHIFT32(h, u, s, 24);
        TEST_SHIFT32(h, u, s, 31);
        for (size_t j = 0; j < VB_ARRAY_LEN(s32_amt); j++) {
            uint32_t k = vb_u32(s32_amt[j]);
            TEST_SHIFT32(h, u, s, k);
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(u64v); i++) {
        uint64_t u = vb_u64(u64v[i]);
        int64_t s = vb_i64((i == 4) ? INT64_MIN
                         : (i == 6) ? -0x0123456789abcdefll
                         : (i == 7) ? -1ll
                                    : (int64_t)(u64v[i] & 0x7fffffffffffffffull));
        TEST_SHIFT64(h, u, s, 0);
        TEST_SHIFT64(h, u, s, 1);
        TEST_SHIFT64(h, u, s, 7);
        TEST_SHIFT64(h, u, s, 16);
        TEST_SHIFT64(h, u, s, 31);
        TEST_SHIFT64(h, u, s, 32);
        TEST_SHIFT64(h, u, s, 33);
        TEST_SHIFT64(h, u, s, 48);
        TEST_SHIFT64(h, u, s, 63);
        for (size_t j = 0; j < VB_ARRAY_LEN(s64_amt); j++) {
            uint32_t k = vb_u32(s64_amt[j]);
            TEST_SHIFT64(h, u, s, k);
        }
    }
    vb_hex32_nl(h);

    return 0;
}
