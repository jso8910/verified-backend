/* Multiplication, division, and remainder for 32-bit and 64-bit integers. */
#include "runtime.h"

static VB_NOINLINE uint32_t u32_const_ops(uint32_t x) {
    uint32_t r = x * 3u;
    r ^= x * 7u;
    r += x * 13u;
    r ^= x / 3u;
    r += x % 3u;
    r ^= x / 5u;
    r += x % 5u;
    r ^= x / 7u;
    r += x % 7u;
    r ^= x / 10u;
    r += x % 10u;
    r ^= x / 16u;
    r += x % 16u;
    return r;
}

static VB_NOINLINE int32_t s32_const_ops(int32_t x) {
    int32_t r = x / 3;
    r += x % 3;
    r ^= x / -5;
    r += x % -5;
    r ^= x / 8;
    r += x % 8;
    return r;
}

int main(void) {
    static const uint32_t u32_pairs[][2] = {
        {0u, 1u}, {1u, 1u}, {42u, 7u}, {43u, 7u},
        {0xffffffffu, 1u}, {0xffffffffu, 2u}, {0xffffffffu, 3u},
        {0xffffffffu, 0x10000u}, {0xffffffffu, 0xffffffffu},
        {0x80000000u, 3u}, {0xdeadbeefu, 0x1234u}, {0x12345678u, 0x87654321u},
    };
    static const int32_t s32_pairs[][2] = {
        {0, 1}, {0, -1}, {17, 5}, {17, -5}, {-17, 5}, {-17, -5},
        {INT32_MIN, 1}, {INT32_MIN, 2}, {INT32_MIN, 3}, {INT32_MIN, -2},
        {INT32_MIN, INT32_MAX}, {INT32_MAX, -1}, {INT32_MAX, INT32_MIN},
        {-123456789, 12345}, {123456789, -12345}, {-123456789, -12345},
    };
    static const uint64_t u64_pairs[][2] = {
        {0ull, 1ull},
        {0xffffffffffffffffull, 1ull},
        {0xffffffffffffffffull, 3ull},
        {0xffffffffffffffffull, 0x100000000ull},
        {0xffffffffffffffffull, 0xffffffffffffffffull},
        {0x0123456789abcdefull, 0x0000000000000007ull},
        {0x0123456789abcdefull, 0x0000000100000003ull},
        {0xfedcba9876543210ull, 0x00000000deadbeefull},
        {0x8000000000000000ull, 0x0000000000000005ull},
        {0x123456789abcdef0ull, 0xfedcba9876543210ull},
    };
    static const int64_t s64_pairs[][2] = {
        {0ll, -1ll},
        {1000000000003ll, 7ll},
        {1000000000003ll, -7ll},
        {-1000000000003ll, 7ll},
        {-1000000000003ll, -7ll},
        {INT64_MIN, 2ll},
        {INT64_MIN, -3ll},
        {INT64_MAX, -1ll},
        {INT64_MAX, 0x100000003ll},
        {-0x0123456789abcdefll, 0x12345678ll},
    };

    uint32_t h = 0x55aa55aau;

    for (size_t i = 0; i < VB_ARRAY_LEN(u32_pairs); i++) {
        uint32_t a = vb_u32(u32_pairs[i][0]);
        uint32_t b = vb_u32(u32_pairs[i][1]);
        vb_hash_u32(&h, a * b);
        vb_hash_u32(&h, a / b);
        vb_hash_u32(&h, a % b);
        vb_hash_u32(&h, u32_const_ops(a));
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(s32_pairs); i++) {
        int32_t a = vb_i32(s32_pairs[i][0]);
        int32_t b = vb_i32(s32_pairs[i][1]);
        /* Safe wrapping multiply via unsigned conversion. */
        vb_hash_u32(&h, (uint32_t)a * (uint32_t)b);
        vb_hash_u32(&h, (uint32_t)(a / b));
        vb_hash_u32(&h, (uint32_t)(a % b));
        if (a > -1000000 && a < 1000000) {
            vb_hash_u32(&h, (uint32_t)(a * -13));
        }
        vb_hash_u32(&h, (uint32_t)s32_const_ops(a));
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(u64_pairs); i++) {
        uint64_t a = vb_u64(u64_pairs[i][0]);
        uint64_t b = vb_u64(u64_pairs[i][1]);
        vb_hash_u64(&h, a * b);
        vb_hash_u64(&h, a / b);
        vb_hash_u64(&h, a % b);
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(s64_pairs); i++) {
        int64_t a = vb_i64(s64_pairs[i][0]);
        int64_t b = vb_i64(s64_pairs[i][1]);
        vb_hash_u64(&h, (uint64_t)a * (uint64_t)b);
        vb_hash_u64(&h, (uint64_t)(a / b));
        vb_hash_u64(&h, (uint64_t)(a % b));
    }
    vb_hex32_nl(h);

    return 0;
}
