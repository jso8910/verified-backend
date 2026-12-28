/* Function calls with 0 to 14 arguments of mixed integer, FP, and pointer types. */
#include "runtime.h"

static uint32_t g_vals[4] = {0x11223344u, 0x55667788u, 0x99aabbccu, 0xddeeff00u};

static VB_NOINLINE uint32_t fn0(void) {
    return 0x10203040u;
}

static VB_NOINLINE uint32_t fn1(int8_t a) {
    uint32_t h = 1u;
    vb_hash_u32(&h, (uint32_t)(int32_t)a);
    return h;
}

static VB_NOINLINE uint32_t fn2(uint32_t a, uint64_t b) {
    uint32_t h = 2u;
    vb_hash_u32(&h, a);
    vb_hash_u64(&h, b);
    return h;
}

static VB_NOINLINE uint32_t fn3(uint8_t a, uint64_t b, int16_t c) {
    uint32_t h = 3u;
    vb_hash_u32(&h, a);
    vb_hash_u64(&h, b);
    vb_hash_u32(&h, (uint32_t)(int32_t)c);
    return h;
}

static VB_NOINLINE uint32_t fn4(uint32_t a, float b, double c, const uint32_t *d) {
    uint32_t h = 4u;
    vb_hash_u32(&h, a);
    vb_hash_u32(&h, vb_f32_bits(b));
    vb_hash_u64(&h, vb_f64_bits(c));
    vb_hash_u32(&h, *d);
    return h;
}

static VB_NOINLINE uint32_t fn5(
    int8_t a, uint16_t b, int32_t c, uint64_t d, float e) {
    uint32_t h = 5u;
    vb_hash_u32(&h, (uint32_t)(int32_t)a);
    vb_hash_u32(&h, b);
    vb_hash_u32(&h, (uint32_t)c);
    vb_hash_u64(&h, d);
    vb_hash_u32(&h, vb_f32_bits(e));
    return h;
}

static VB_NOINLINE uint32_t fn6(
    uint32_t a, uint32_t b, uint32_t c, uint32_t d, uint32_t e, uint64_t f) {
    uint32_t h = 6u;
    vb_hash_u32(&h, a); vb_hash_u32(&h, b); vb_hash_u32(&h, c);
    vb_hash_u32(&h, d); vb_hash_u32(&h, e); vb_hash_u64(&h, f);
    return h;
}

static VB_NOINLINE uint32_t fn7(
    uint8_t a, uint64_t b, uint8_t c, double d, int16_t e, int64_t f, const uint32_t *g) {
    uint32_t h = 7u;
    vb_hash_u32(&h, a); vb_hash_u64(&h, b); vb_hash_u32(&h, c);
    vb_hash_u64(&h, vb_f64_bits(d)); vb_hash_u32(&h, (uint32_t)(int32_t)e);
    vb_hash_u64(&h, (uint64_t)f); vb_hash_u32(&h, *g);
    return h;
}

static VB_NOINLINE uint32_t fn8(
    uint32_t a, int32_t b, uint64_t c, float d,
    uint8_t e, double f, int16_t g, uint32_t h0) {
    uint32_t h = 8u;
    vb_hash_u32(&h, a); vb_hash_u32(&h, (uint32_t)b); vb_hash_u64(&h, c);
    vb_hash_u32(&h, vb_f32_bits(d)); vb_hash_u32(&h, e);
    vb_hash_u64(&h, vb_f64_bits(f)); vb_hash_u32(&h, (uint32_t)(int32_t)g);
    vb_hash_u32(&h, h0);
    return h;
}

static VB_NOINLINE uint32_t fn9(
    uint32_t a, uint8_t b, uint16_t c, int32_t d, uint64_t e,
    float f, double g, const uint32_t *p, int8_t i) {
    uint32_t h = 9u;
    vb_hash_u32(&h, a); vb_hash_u32(&h, b); vb_hash_u32(&h, c);
    vb_hash_u32(&h, (uint32_t)d); vb_hash_u64(&h, e);
    vb_hash_u32(&h, vb_f32_bits(f)); vb_hash_u64(&h, vb_f64_bits(g));
    vb_hash_u32(&h, *p); vb_hash_u32(&h, (uint32_t)(int32_t)i);
    return h;
}

static VB_NOINLINE uint32_t fn10(
    uint32_t a, uint64_t b, float c, uint8_t d, int64_t e,
    double f, uint16_t g, const uint32_t *p, int32_t i, uint32_t j) {
    uint32_t h = 10u;
    vb_hash_u32(&h, a); vb_hash_u64(&h, b); vb_hash_u32(&h, vb_f32_bits(c));
    vb_hash_u32(&h, d); vb_hash_u64(&h, (uint64_t)e);
    vb_hash_u64(&h, vb_f64_bits(f)); vb_hash_u32(&h, g);
    vb_hash_u32(&h, *p); vb_hash_u32(&h, (uint32_t)i); vb_hash_u32(&h, j);
    return h;
}

static VB_NOINLINE uint32_t fn11(
    uint32_t a, int8_t b, uint64_t c, uint32_t d, double e, uint16_t f,
    float g, int64_t i, uint8_t j, const uint32_t *p, int32_t k) {
    uint32_t h = 11u;
    vb_hash_u32(&h, a); vb_hash_u32(&h, (uint32_t)(int32_t)b); vb_hash_u64(&h, c);
    vb_hash_u32(&h, d); vb_hash_u64(&h, vb_f64_bits(e)); vb_hash_u32(&h, f);
    vb_hash_u32(&h, vb_f32_bits(g)); vb_hash_u64(&h, (uint64_t)i);
    vb_hash_u32(&h, j); vb_hash_u32(&h, *p); vb_hash_u32(&h, (uint32_t)k);
    return h;
}

static VB_NOINLINE uint32_t fn12(
    uint32_t a0, uint32_t a1, uint64_t a2, int8_t a3, double a4, uint16_t a5,
    float a6, int32_t a7, uint64_t a8, const uint32_t *a9, uint8_t a10, int16_t a11) {
    uint32_t h = 12u;
    vb_hash_u32(&h, a0); vb_hash_u32(&h, a1); vb_hash_u64(&h, a2);
    vb_hash_u32(&h, (uint32_t)(int32_t)a3); vb_hash_u64(&h, vb_f64_bits(a4));
    vb_hash_u32(&h, a5); vb_hash_u32(&h, vb_f32_bits(a6));
    vb_hash_u32(&h, (uint32_t)a7); vb_hash_u64(&h, a8);
    vb_hash_u32(&h, *a9); vb_hash_u32(&h, a10);
    vb_hash_u32(&h, (uint32_t)(int32_t)a11);
    return h;
}

static VB_NOINLINE uint32_t fn13(
    uint8_t a0, int16_t a1, uint32_t a2, uint64_t a3, float a4, double a5,
    const uint32_t *a6, int8_t a7, uint16_t a8, int32_t a9, int64_t a10,
    uint32_t a11, float a12) {
    uint32_t h = 13u;
    vb_hash_u32(&h, a0); vb_hash_u32(&h, (uint32_t)(int32_t)a1);
    vb_hash_u32(&h, a2); vb_hash_u64(&h, a3); vb_hash_u32(&h, vb_f32_bits(a4));
    vb_hash_u64(&h, vb_f64_bits(a5)); vb_hash_u32(&h, *a6);
    vb_hash_u32(&h, (uint32_t)(int32_t)a7); vb_hash_u32(&h, a8);
    vb_hash_u32(&h, (uint32_t)a9); vb_hash_u64(&h, (uint64_t)a10);
    vb_hash_u32(&h, a11); vb_hash_u32(&h, vb_f32_bits(a12));
    return h;
}

static VB_NOINLINE uint32_t fn14(
    uint32_t a0, uint64_t a1, int8_t a2, float a3, double a4,
    uint16_t a5, int32_t a6, const uint32_t *a7, int64_t a8,
    uint8_t a9, uint32_t a10, int16_t a11, double a12, uint64_t a13) {
    uint32_t h = 14u;
    vb_hash_u32(&h, a0); vb_hash_u64(&h, a1); vb_hash_u32(&h, (uint32_t)(int32_t)a2);
    vb_hash_u32(&h, vb_f32_bits(a3)); vb_hash_u64(&h, vb_f64_bits(a4));
    vb_hash_u32(&h, a5); vb_hash_u32(&h, (uint32_t)a6); vb_hash_u32(&h, *a7);
    vb_hash_u64(&h, (uint64_t)a8); vb_hash_u32(&h, a9); vb_hash_u32(&h, a10);
    vb_hash_u32(&h, (uint32_t)(int32_t)a11); vb_hash_u64(&h, vb_f64_bits(a12));
    vb_hash_u64(&h, a13);
    return h;
}

int main(void) {
    uint32_t u = vb_u32(0x13579bdfu);
    int32_t s = vb_i32(-0x1234567);
    uint64_t u64 = vb_u64(0x0123456789abcdefull);
    int64_t s64 = vb_i64(-0x0fedcba987654321ll);
    float f0 = vb_in_f32(1.5f);
    float f1 = vb_in_f32(-2.25f);
    double d0 = vb_in_f64(3.125);
    double d1 = vb_in_f64(-1024.5);
    const uint32_t *p0 = (const uint32_t *)vb_ptr(&g_vals[0]);
    const uint32_t *p1 = (const uint32_t *)vb_ptr(&g_vals[1]);
    const uint32_t *p2 = (const uint32_t *)vb_ptr(&g_vals[2]);
    const uint32_t *p3 = (const uint32_t *)vb_ptr(&g_vals[3]);

    uint32_t h = 0u;
    vb_hash_u32(&h, fn0());
    vb_hash_u32(&h, fn1((int8_t)-17));
    vb_hash_u32(&h, fn2(u, u64));
    vb_hash_u32(&h, fn3((uint8_t)0xfe, u64, (int16_t)-1234));
    vb_hash_u32(&h, fn4(u, f0, d0, p0));
    vb_hash_u32(&h, fn5((int8_t)-5, (uint16_t)0xabcd, s, u64, f1));
    vb_hash_u32(&h, fn6(u, u + 1u, u + 2u, u + 3u, u + 4u, u64));
    vb_hash_u32(&h, fn7((uint8_t)9, u64, (uint8_t)250, d0, (int16_t)-32000, s64, p1));
    vb_hash_u32(&h, fn8(u, s, u64, f0, (uint8_t)77, d1, (int16_t)12345, u ^ 0xffu));
    vb_hash_u32(&h, fn9(u, (uint8_t)3, (uint16_t)65000, s, u64, f0, d0, p2, (int8_t)-128));
    vb_hash_u32(&h, fn10(u, u64, f1, (uint8_t)19, s64, d1, (uint16_t)4097, p3, s, u + 9u));
    vb_hash_u32(&h, fn11(u, (int8_t)-42, u64, u + 5u, d0, (uint16_t)777, f0, s64, (uint8_t)200, p0, s));
    vb_hash_u32(&h, fn12(u, u + 1u, u64, (int8_t)-9, d1, (uint16_t)1234, f1, s, ~u64, p1, (uint8_t)55, (int16_t)-300));
    vb_hash_u32(&h, fn13((uint8_t)12, (int16_t)-77, u, u64, f0, d0, p2, (int8_t)63, (uint16_t)5555, s, s64, u ^ 7u, f1));
    vb_hash_u32(&h, fn14(u, u64, (int8_t)-100, f0, d0, (uint16_t)999, s, p3, s64, (uint8_t)255, u + 42u, (int16_t)32000, d1, ~u64));
    vb_hex32_nl(h);

    return 0;
}
