/* Float and double arithmetic, conversions, and comparisons with NaN,
 * infinities, signed zero, and subnormals. Prints bits ("nan" for any NaN). */
#include "runtime.h"

static bool is_nan32(uint32_t b) {
    return (b & 0x7f800000u) == 0x7f800000u && (b & 0x007fffffu) != 0u;
}

static bool is_nan64(uint64_t b) {
    return (b & 0x7ff0000000000000ull) == 0x7ff0000000000000ull &&
           (b & 0x000fffffffffffffull) != 0ull;
}

static void hash_f32(uint32_t *h, float v) {
    uint32_t b = vb_f32_bits(v);
    vb_hash_u32(h, is_nan32(b) ? 0x7fc00000u : b);
}

static void hash_f64(uint32_t *h, double v) {
    uint64_t b = vb_f64_bits(v);
    vb_hash_u64(h, is_nan64(b) ? 0x7ff8000000000000ull : b);
}

static uint32_t cmp_bits_f32(float a, float b) {
    return ((a == b) ? 1u : 0u) |
           ((a != b) ? 2u : 0u) |
           ((a <  b) ? 4u : 0u) |
           ((a <= b) ? 8u : 0u) |
           ((a >  b) ? 16u : 0u) |
           ((a >= b) ? 32u : 0u);
}

static uint32_t cmp_bits_f64(double a, double b) {
    return ((a == b) ? 1u : 0u) |
           ((a != b) ? 2u : 0u) |
           ((a <  b) ? 4u : 0u) |
           ((a <= b) ? 8u : 0u) |
           ((a >  b) ? 16u : 0u) |
           ((a >= b) ? 32u : 0u);
}

int main(void) {
    static const uint32_t f32_raw[] = {
        0x00000000u, /* +0.0 */
        0x80000000u, /* -0.0 */
        0x7f800000u, /* +inf */
        0xff800000u, /* -inf */
        0x7fc00000u, /* +qNaN */
        0x00000001u, /* min subnormal */
        0x007fffffu, /* max subnormal */
        0x00800000u, /* min normal */
        0x3fc00000u, /*  1.5 */
        0xc0500000u, /* -3.25 */
        0x7f7fffffu, /* max normal */
    };
    static const uint64_t f64_raw[] = {
        0x0000000000000000ull, /* +0.0 */
        0x8000000000000000ull, /* -0.0 */
        0x7ff0000000000000ull, /* +inf */
        0xfff0000000000000ull, /* -inf */
        0x7ff8000000000000ull, /* +qNaN */
        0x0000000000000001ull, /* min subnormal */
        0x000fffffffffffffull, /* max subnormal */
        0x0010000000000000ull, /* min normal */
        0x3ff8000000000000ull, /*  1.5 */
        0xc00a000000000000ull, /* -3.25 */
        0x7fefffffffffffffull, /* max normal */
    };

    float fp0 = vb_in_f32(vb_bits_f32(0x00000000u));
    float fn0 = vb_in_f32(vb_bits_f32(0x80000000u));
    float finf = vb_in_f32(vb_bits_f32(0x7f800000u));
    float fninf = vb_in_f32(vb_bits_f32(0xff800000u));
    float fqnan = vb_in_f32(vb_bits_f32(0xffc00001u));
    float fsub = vb_in_f32(vb_bits_f32(0x00000001u));
    float fmax = vb_in_f32(vb_bits_f32(0x7f7fffffu));
    float fone = vb_in_f32(1.0f);
    float ftwo = vb_in_f32(2.0f);

    vb_puts("f32\n");
    vb_f32_nl(fp0 + fn0);
    vb_f32_nl(fn0 + fn0);
    vb_f32_nl(fn0 - fp0);
    vb_f32_nl(-fp0);
    vb_f32_nl(-fn0);
    vb_f32_nl(fone / fp0);
    vb_f32_nl(fone / fn0);
    vb_f32_nl(fp0 / fp0);
    vb_f32_nl(finf - finf);
    vb_f32_nl(finf * fp0);
    vb_f32_nl(finf + fninf);
    vb_f32_nl(fsub + fsub);
    vb_f32_nl(fsub / ftwo);
    vb_f32_nl(fmax * ftwo);
    vb_f32_nl(fqnan + fone);

    double dp0 = vb_in_f64(vb_bits_f64(0x0000000000000000ull));
    double dn0 = vb_in_f64(vb_bits_f64(0x8000000000000000ull));
    double dinf = vb_in_f64(vb_bits_f64(0x7ff0000000000000ull));
    double dninf = vb_in_f64(vb_bits_f64(0xfff0000000000000ull));
    double dqnan = vb_in_f64(vb_bits_f64(0xfff8000000000001ull));
    double dsub = vb_in_f64(vb_bits_f64(0x0000000000000001ull));
    double dmax = vb_in_f64(vb_bits_f64(0x7fefffffffffffffull));
    double done = vb_in_f64(1.0);
    double dtwo = vb_in_f64(2.0);

    vb_puts("f64\n");
    vb_f64_nl(dp0 + dn0);
    vb_f64_nl(dn0 + dn0);
    vb_f64_nl(dn0 - dp0);
    vb_f64_nl(-dp0);
    vb_f64_nl(-dn0);
    vb_f64_nl(done / dp0);
    vb_f64_nl(done / dn0);
    vb_f64_nl(dp0 / dp0);
    vb_f64_nl(dinf - dinf);
    vb_f64_nl(dinf * dp0);
    vb_f64_nl(dinf + dninf);
    vb_f64_nl(dsub + dsub);
    vb_f64_nl(dsub / dtwo);
    vb_f64_nl(dmax * dtwo);
    vb_f64_nl(dqnan + done);

    uint32_t h = 0x6a09e667u;
    for (size_t i = 0; i < VB_ARRAY_LEN(f32_raw); i++) {
        float a = vb_in_f32(vb_bits_f32(f32_raw[i]));
        hash_f32(&h, -a);
        hash_f64(&h, (double)a);
        for (size_t j = 0; j < VB_ARRAY_LEN(f32_raw); j++) {
            float b = vb_in_f32(vb_bits_f32(f32_raw[j]));
            hash_f32(&h, a + b);
            hash_f32(&h, a - b);
            hash_f32(&h, a * b);
            hash_f32(&h, a / b);
            vb_hash_u32(&h, cmp_bits_f32(a, b));
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(f64_raw); i++) {
        double a = vb_in_f64(vb_bits_f64(f64_raw[i]));
        hash_f64(&h, -a);
        hash_f32(&h, (float)a);
        for (size_t j = 0; j < VB_ARRAY_LEN(f64_raw); j++) {
            double b = vb_in_f64(vb_bits_f64(f64_raw[j]));
            hash_f64(&h, a + b);
            hash_f64(&h, a - b);
            hash_f64(&h, a * b);
            hash_f64(&h, a / b);
            vb_hash_u32(&h, cmp_bits_f64(a, b));
        }
    }
    vb_hex32_nl(h);

    /* In-range finite FP -> integer conversions (exact C17 bounds). */
    static const float f32_to_s32[] = {0.0f, -0.0f, 0.9f, -0.9f, 42.75f, -42.75f, 0x1.fffffep+30f, -0x1p+31f};
    static const float f32_to_u32[] = {0.0f, -0.0f, 0.9f, 42.75f, 0x1.fffffep+31f};
    static const float f32_to_s64[] = {0.0f, -0.0f, 0.9f, -0.9f, 0x1.fffffep+62f, -0x1p+63f};
    static const float f32_to_u64[] = {0.0f, -0.0f, 0.9f, 0x1.fffffep+63f};
    for (size_t i = 0; i < VB_ARRAY_LEN(f32_to_s32); i++) {
        vb_hash_u32(&h, (uint32_t)(int32_t)vb_in_f32(f32_to_s32[i]));
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(f32_to_u32); i++) {
        vb_hash_u32(&h, (uint32_t)vb_in_f32(f32_to_u32[i]));
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(f32_to_s64); i++) {
        vb_hash_u64(&h, (uint64_t)(int64_t)vb_in_f32(f32_to_s64[i]));
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(f32_to_u64); i++) {
        vb_hash_u64(&h, (uint64_t)vb_in_f32(f32_to_u64[i]));
    }

    static const double f64_to_s32[] = {0.0, -0.0, 0.9, -0.9, 2147483647.0, -2147483648.0};
    static const double f64_to_u32[] = {0.0, -0.0, 0.9, 4294967295.0};
    static const double f64_to_s64[] = {0.0, -0.0, 0.9, -0.9, 0x1.fffffffffffffp+62, -0x1p+63};
    static const double f64_to_u64[] = {0.0, -0.0, 0.9, 0x1.fffffffffffffp+63};
    for (size_t i = 0; i < VB_ARRAY_LEN(f64_to_s32); i++) {
        vb_hash_u32(&h, (uint32_t)(int32_t)vb_in_f64(f64_to_s32[i]));
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(f64_to_u32); i++) {
        vb_hash_u32(&h, (uint32_t)vb_in_f64(f64_to_u32[i]));
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(f64_to_s64); i++) {
        vb_hash_u64(&h, (uint64_t)(int64_t)vb_in_f64(f64_to_s64[i]));
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(f64_to_u64); i++) {
        vb_hash_u64(&h, (uint64_t)vb_in_f64(f64_to_u64[i]));
    }

    /* Integer -> FP conversions including rounding boundaries. */
    static const int32_t i32v[] = {0, 1, -1, 16777217, -16777217, INT32_MIN, INT32_MAX};
    static const uint32_t u32v[] = {0u, 1u, 16777217u, 16777219u, 0x80000000u, UINT32_MAX};
    static const int64_t i64v[] = {
        0ll, 1ll, -1ll, (1ll << 24) + 1ll, (1ll << 53) + 1ll,
        -((1ll << 53) + 1ll), INT64_MIN, INT64_MAX
    };
    static const uint64_t u64v[] = {
        0ull, 1ull, (1ull << 24) + 1ull, (1ull << 53) + 1ull,
        0x0123456789abcdefull, 0x8000000000000000ull, UINT64_MAX
    };
    for (size_t i = 0; i < VB_ARRAY_LEN(i32v); i++) {
        int32_t x = vb_i32(i32v[i]);
        hash_f32(&h, (float)x);
        hash_f64(&h, (double)x);
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(u32v); i++) {
        uint32_t x = vb_u32(u32v[i]);
        hash_f32(&h, (float)x);
        hash_f64(&h, (double)x);
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(i64v); i++) {
        int64_t x = vb_i64(i64v[i]);
        hash_f32(&h, (float)x);
        hash_f64(&h, (double)x);
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(u64v); i++) {
        uint64_t x = vb_u64(u64v[i]);
        hash_f32(&h, (float)x);
        hash_f64(&h, (double)x);
    }

    vb_hex32_nl(h);
    return 0;
}
