/* Variadic functions with int, long long, double, pointers, structs, and va_copy. */
#include "runtime.h"
#include <stdarg.h>

typedef struct { uint8_t b[3]; } vs3_t;
typedef struct { uint32_t a; uint32_t b; } vs8_t;
typedef struct { uint8_t b[17]; } vs17_t;
typedef struct { uint64_t a; uint64_t b; uint64_t c; } vs24_t;

static uint32_t g_vdata[3] = {0x11223344u, 0x55667788u, 0x99aabbccu};

static void hash_bytes(uint32_t *h, const uint8_t *b, size_t n) {
    for (size_t i = 0; i < n; i++) {
        vb_hash_u32(h, b[i]);
    }
}

static uint32_t hash_str(const char *s) {
    uint32_t h = 0x811c9dc5u;
    while (*s != '\0') {
        vb_hash_u32(&h, (uint8_t)*s++);
    }
    return h;
}

static VB_NOINLINE uint32_t consume_tail(va_list ap) {
    uint32_t h = 0x77u;
    int i0 = va_arg(ap, int);
    long long ll0 = va_arg(ap, long long);
    double d0 = va_arg(ap, double);
    const char *s0 = va_arg(ap, const char *);
    vs3_t st3 = va_arg(ap, vs3_t);
    vs17_t st17 = va_arg(ap, vs17_t);
    const uint32_t *p0 = va_arg(ap, const uint32_t *);
    vs24_t st24 = va_arg(ap, vs24_t);

    vb_hash_u32(&h, (uint32_t)i0);
    vb_hash_u64(&h, (uint64_t)ll0);
    vb_hash_u64(&h, vb_f64_bits(d0));
    vb_hash_u32(&h, hash_str(s0));
    hash_bytes(&h, st3.b, sizeof st3.b);
    hash_bytes(&h, st17.b, sizeof st17.b);
    vb_hash_u32(&h, *p0);
    vb_hash_u64(&h, st24.a);
    vb_hash_u64(&h, st24.b);
    vb_hash_u64(&h, st24.c);
    return h;
}

static VB_NOINLINE uint32_t va_mixed(int lead, ...) {
    va_list ap;
    va_list cp;
    va_start(ap, lead);

    uint32_t h = (uint32_t)lead;
    /* Read promoted char/short as int, promoted float as double. */
    vb_hash_u32(&h, (uint32_t)va_arg(ap, int));
    vb_hash_u32(&h, (uint32_t)va_arg(ap, int));
    vb_hash_u32(&h, va_arg(ap, unsigned int));
    vb_hash_u64(&h, va_arg(ap, unsigned long long));
    vb_hash_u64(&h, vb_f64_bits(va_arg(ap, double)));
    vs8_t st8 = va_arg(ap, vs8_t);
    vb_hash_u32(&h, st8.a);
    vb_hash_u32(&h, st8.b);

    va_copy(cp, ap);
    uint32_t t1 = consume_tail(cp);
    va_end(cp);
    uint32_t t2 = consume_tail(ap);
    va_end(ap);

    vb_hash_u32(&h, t1);
    vb_hash_u32(&h, (t1 == t2) ? 1u : 0u);
    return h;
}

static VB_NOINLINE uint32_t va_sum_ints(uint32_t count, ...) {
    va_list ap;
    va_start(ap, count);
    uint32_t h = 0u;
    for (uint32_t i = 0; i < count; i++) {
        vb_hash_u32(&h, (uint32_t)va_arg(ap, int));
    }
    va_end(ap);
    return h;
}

/* The named arguments use up the argument registers of every ABI. */
static VB_NOINLINE uint32_t va_after_many(
    uint32_t a, uint32_t b, uint32_t c, uint32_t d, uint32_t e, uint32_t f,
    uint32_t g, uint32_t i, uint32_t j, uint32_t k, ...) {
    va_list ap;
    va_start(ap, k);
    uint32_t h = a ^ b ^ c ^ d ^ e ^ f ^ g ^ i ^ j ^ k;
    vb_hash_u32(&h, (uint32_t)va_arg(ap, int));
    vb_hash_u64(&h, va_arg(ap, unsigned long long));
    vb_hash_u32(&h, (uint32_t)va_arg(ap, int));
    va_end(ap);
    return h;
}

int main(void) {
    vs3_t s3 = {{0x11u, 0x22u, 0x33u}};
    vs8_t s8 = {vb_u32(0xaaaa1111u), vb_u32(0xbbbb2222u)};
    vs17_t s17;
    uint32_t rng = vb_u32(0x24681357u);
    for (size_t i = 0; i < sizeof s17.b; i++) {
        s17.b[i] = (uint8_t)vb_rng_next(&rng);
    }
    vs24_t s24 = {
        vb_u64(0x0123456789abcdefull),
        vb_u64(0xfedcba9876543210ull),
        vb_u64(0x0011223344556677ull),
    };

    uint8_t promoted_u8 = (uint8_t)vb_u32(0xeeu);
    int16_t promoted_s16 = (int16_t)vb_i32(-1234);
    float promoted_f = vb_in_f32(1.5f);

    uint32_t h = 0u;
    vb_hash_u32(&h, va_mixed(
        (int)vb_i32(7),
        promoted_u8,
        promoted_s16,
        vb_u32(0xdeadbeefu),
        (unsigned long long)vb_u64(0x123456789abcdef0ull),
        promoted_f,
        s8,
        (int)vb_i32(-99),
        (long long)vb_i64(-0x0123456789abcdefll),
        vb_in_f64(-6.25),
        "varargs",
        s3,
        s17,
        (const uint32_t *)vb_ptr(&g_vdata[1]),
        s24));

    vb_hash_u32(&h, va_sum_ints(vb_u32(0u)));
    vb_hash_u32(&h, va_sum_ints(vb_u32(1u), 42));
    vb_hash_u32(&h, va_sum_ints(vb_u32(5u), -1, 2, -3, 4, -5));
    vb_hash_u32(&h, va_sum_ints(vb_u32(10u), 1, 2, 3, 4, 5, 6, 7, 8, 9, 10));
    vb_hash_u32(&h, va_after_many(
        vb_u32(1u), 2u, 4u, 8u, 16u, 32u, 64u, 128u, 256u, 512u,
        -6, 0x123456789abcdef0ull, 77));

    vb_hex32_nl(h);
    return 0;
}
