/* Arithmetic, bitwise ops, and sign/zero extension across 8, 16, 32, and 64 bits. */
#include "runtime.h"

static bool s32_add_ok(int32_t a, int32_t b) {
    if (b > 0 && a > INT32_MAX - b) {
        return false;
    }
    if (b < 0 && a < INT32_MIN - b) {
        return false;
    }
    return true;
}

static bool s32_sub_ok(int32_t a, int32_t b) {
    if (b < 0 && a > INT32_MAX + b) {
        return false;
    }
    if (b > 0 && a < INT32_MIN + b) {
        return false;
    }
    return true;
}

static bool s64_add_ok(int64_t a, int64_t b) {
    if (b > 0 && a > INT64_MAX - b) {
        return false;
    }
    if (b < 0 && a < INT64_MIN - b) {
        return false;
    }
    return true;
}

static bool s64_sub_ok(int64_t a, int64_t b) {
    if (b < 0 && a > INT64_MAX + b) {
        return false;
    }
    if (b > 0 && a < INT64_MIN + b) {
        return false;
    }
    return true;
}

int main(void) {
    static const uint8_t u8v[] = {0u, 1u, 127u, 128u, 254u, 255u};
    static const int8_t s8v[] = {-128, -127, -1, 0, 1, 126, 127};
    static const uint16_t u16v[] = {0u, 1u, 32767u, 32768u, 65534u, 65535u};
    static const int16_t s16v[] = {-32768, -32767, -1, 0, 1, 32766, 32767};
    static const uint32_t u32v[] = {
        0u, 1u, 0x7ffffffeu, 0x7fffffffu, 0x80000000u, 0xfffffffeu, 0xffffffffu
    };
    static const int32_t s32v[] = {
        INT32_MIN, INT32_MIN + 1, -1, 0, 1, INT32_MAX - 1, INT32_MAX
    };
    static const uint64_t u64v[] = {
        0ull, 1ull, 0xffffffffull, 0x100000000ull,
        0x7fffffffffffffffull, 0x8000000000000000ull, 0xffffffffffffffffull
    };
    static const int64_t s64v[] = {
        INT64_MIN, INT64_MIN + 1, -0x100000001ll, -1ll, 0ll, 1ll,
        0x100000001ll, INT64_MAX - 1, INT64_MAX
    };

    uint32_t h = 0x12345678u;

    for (size_t i = 0; i < VB_ARRAY_LEN(u8v); i++) {
        uint8_t a = (uint8_t)vb_u32(u8v[i]);
        vb_hash_u32(&h, (uint8_t)(~a));
        vb_hash_u32(&h, (uint8_t)(0u - (uint32_t)a));
        for (size_t j = 0; j < VB_ARRAY_LEN(u8v); j++) {
            uint8_t b = (uint8_t)vb_u32(u8v[j]);
            vb_hash_u32(&h, (uint8_t)(a + b));
            vb_hash_u32(&h, (uint8_t)(a - b));
            vb_hash_u32(&h, (uint8_t)(a & b));
            vb_hash_u32(&h, (uint8_t)(a | b));
            vb_hash_u32(&h, (uint8_t)(a ^ b));
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(s8v); i++) {
        int8_t a = (int8_t)vb_i32(s8v[i]);
        vb_hash_u32(&h, (uint32_t)(int32_t)a);
        vb_hash_u64(&h, (uint64_t)(int64_t)a);
        if (a != -128) {
            vb_hash_u32(&h, (uint32_t)(-a));
        }
        for (size_t j = 0; j < VB_ARRAY_LEN(s8v); j++) {
            int8_t b = (int8_t)vb_i32(s8v[j]);
            vb_hash_u32(&h, (uint32_t)((int32_t)a + (int32_t)b));
            vb_hash_u32(&h, (uint32_t)((int32_t)a - (int32_t)b));
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(u16v); i++) {
        uint16_t a = (uint16_t)vb_u32(u16v[i]);
        vb_hash_u32(&h, (uint16_t)(~a));
        vb_hash_u32(&h, (uint16_t)(0u - (uint32_t)a));
        for (size_t j = 0; j < VB_ARRAY_LEN(u16v); j++) {
            uint16_t b = (uint16_t)vb_u32(u16v[j]);
            vb_hash_u32(&h, (uint16_t)(a + b));
            vb_hash_u32(&h, (uint16_t)(a - b));
            vb_hash_u32(&h, (uint16_t)(a ^ b));
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(s16v); i++) {
        int16_t a = (int16_t)vb_i32(s16v[i]);
        vb_hash_u32(&h, (uint32_t)(int32_t)a);
        vb_hash_u64(&h, (uint64_t)(int64_t)a);
        if (a != -32768) {
            vb_hash_u32(&h, (uint32_t)(-a));
        }
        for (size_t j = 0; j < VB_ARRAY_LEN(s16v); j++) {
            int16_t b = (int16_t)vb_i32(s16v[j]);
            vb_hash_u32(&h, (uint32_t)((int32_t)a + (int32_t)b));
            vb_hash_u32(&h, (uint32_t)((int32_t)a - (int32_t)b));
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(u32v); i++) {
        uint32_t a = vb_u32(u32v[i]);
        vb_hash_u32(&h, ~a);
        vb_hash_u32(&h, 0u - a);
        vb_hash_u64(&h, (uint64_t)a);
        for (size_t j = 0; j < VB_ARRAY_LEN(u32v); j++) {
            uint32_t b = vb_u32(u32v[j]);
            vb_hash_u32(&h, a + b);
            vb_hash_u32(&h, a - b);
            vb_hash_u32(&h, a & b);
            vb_hash_u32(&h, a | b);
            vb_hash_u32(&h, a ^ b);
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(s32v); i++) {
        int32_t a = vb_i32(s32v[i]);
        vb_hash_u64(&h, (uint64_t)(int64_t)a);
        if (a != INT32_MIN) {
            vb_hash_u32(&h, (uint32_t)(-a));
        }
        for (size_t j = 0; j < VB_ARRAY_LEN(s32v); j++) {
            int32_t b = vb_i32(s32v[j]);
            if (s32_add_ok(a, b)) {
                vb_hash_u32(&h, (uint32_t)(a + b));
            }
            if (s32_sub_ok(a, b)) {
                vb_hash_u32(&h, (uint32_t)(a - b));
            }
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(u64v); i++) {
        uint64_t a = vb_u64(u64v[i]);
        vb_hash_u64(&h, ~a);
        vb_hash_u64(&h, 0ull - a);
        vb_hash_u32(&h, (uint32_t)a);
        vb_hash_u32(&h, (uint16_t)a);
        vb_hash_u32(&h, (uint8_t)a);
        for (size_t j = 0; j < VB_ARRAY_LEN(u64v); j++) {
            uint64_t b = vb_u64(u64v[j]);
            vb_hash_u64(&h, a + b);
            vb_hash_u64(&h, a - b);
            vb_hash_u64(&h, a & b);
            vb_hash_u64(&h, a | b);
            vb_hash_u64(&h, a ^ b);
        }
    }
    vb_hex32_nl(h);

    for (size_t i = 0; i < VB_ARRAY_LEN(s64v); i++) {
        int64_t a = vb_i64(s64v[i]);
        if (a != INT64_MIN) {
            vb_hash_u64(&h, (uint64_t)(-a));
        }
        for (size_t j = 0; j < VB_ARRAY_LEN(s64v); j++) {
            int64_t b = vb_i64(s64v[j]);
            if (s64_add_ok(a, b)) {
                vb_hash_u64(&h, (uint64_t)(a + b));
            }
            if (s64_sub_ok(a, b)) {
                vb_hash_u64(&h, (uint64_t)(a - b));
            }
        }
    }
    vb_hex32_nl(h);

    return 0;
}
