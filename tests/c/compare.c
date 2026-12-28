/* Comparisons in branches, materialized values, ternary ?:, and short-circuit logic. */
#include "runtime.h"

#define CMP_ONE(h, a, b, op, tag) do { \
    uint32_t v_ = ((a) op (b)) ? 1u : 0u; \
    uint32_t br_ = 0u; \
    if ((a) op (b)) { \
        br_ = 0x100u + (tag); \
    } else { \
        br_ = 0x200u + (tag); \
    } \
    uint32_t sel_ = ((a) op (b)) ? (0xaaa00000u ^ (tag)) : (0x55500000u ^ (tag)); \
    vb_hash_u32(&(h), v_ + br_); \
    vb_hash_u32(&(h), sel_); \
} while (0)

#define CMP_ALL(h, a, b) do { \
    CMP_ONE(h, a, b, ==, 1u); \
    CMP_ONE(h, a, b, !=, 2u); \
    CMP_ONE(h, a, b, <,  3u); \
    CMP_ONE(h, a, b, <=, 4u); \
    CMP_ONE(h, a, b, >,  5u); \
    CMP_ONE(h, a, b, >=, 6u); \
} while (0)

static VB_NOINLINE uint32_t bump(uint32_t *counter, uint32_t val) {
    *counter += val;
    return val;
}

int main(void) {
    static const int32_t s32v[] = {INT32_MIN, -100, -1, 0, 1, 100, INT32_MAX};
    static const uint32_t u32v[] = {0u, 1u, 100u, 0x7fffffffu, 0x80000000u, 0xffffffffu};
    static const int64_t s64v[] = {
        INT64_MIN, -0x100000001ll, -0x100000000ll, -1ll, 0ll,
        1ll, 0x100000000ll, 0x100000001ll, INT64_MAX
    };
    static const uint64_t u64v[] = {
        0ull, 1ull, 0xffffffffull, 0x100000000ull,
        0x100000001ull, 0x7fffffffffffffffull, 0x8000000000000000ull,
        0xffffffffffffffffull
    };

    uint32_t h = 0x31415926u;

    for (size_t i = 0; i < VB_ARRAY_LEN(s32v); i++) {
        int32_t a = vb_i32(s32v[i]);
        for (size_t j = 0; j < VB_ARRAY_LEN(s32v); j++) {
            int32_t b = vb_i32(s32v[j]);
            CMP_ALL(h, a, b);
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(u32v); i++) {
        uint32_t a = vb_u32(u32v[i]);
        for (size_t j = 0; j < VB_ARRAY_LEN(u32v); j++) {
            uint32_t b = vb_u32(u32v[j]);
            CMP_ALL(h, a, b);
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(s64v); i++) {
        int64_t a = vb_i64(s64v[i]);
        for (size_t j = 0; j < VB_ARRAY_LEN(s64v); j++) {
            int64_t b = vb_i64(s64v[j]);
            CMP_ALL(h, a, b);
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(u64v); i++) {
        uint64_t a = vb_u64(u64v[i]);
        for (size_t j = 0; j < VB_ARRAY_LEN(u64v); j++) {
            uint64_t b = vb_u64(u64v[j]);
            CMP_ALL(h, a, b);
        }
    }
    vb_hex32_nl(h);

    /* A comparison is 0 or 1, so that other bits of it are 0. */
    uint32_t bits = 0u;
    for (uint32_t i = 0; i < 4u; i++) {
        uint32_t less = (uint32_t)(vb_u32(i) < vb_u32(2u));
        bits = (bits << 8) | ((less & 1u) << 4) | (less & 2u) | (less & 3u);
    }
    vb_hex32_nl(bits);

    /* Short-circuit &&, ||, ! with deterministic side effects. */
    uint32_t count = 0u;
    for (uint32_t i = 0; i < 16u; i++) {
        uint32_t x = vb_u32(i);
        uint32_t r1 = (bump(&count, x & 1u) != 0u) && (bump(&count, x & 2u) != 0u);
        uint32_t r2 = (bump(&count, x & 4u) != 0u) || (bump(&count, x & 8u) != 0u);
        uint32_t r3 = !(x == 5u);
        vb_hash_u32(&h, (r1 << 2) | (r2 << 1) | r3);
        vb_hash_u32(&h, count);
    }
    vb_hex32_nl(h);

    return 0;
}
