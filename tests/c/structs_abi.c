/* Passing and returning structures of every size from 1 to 40 bytes,
 * plus mixed-field aligned structures (checked only by named fields). */
#include "runtime.h"

#define FOR_EACH_SIZE(X) \
    X(1)  X(2)  X(3)  X(4)  X(5)  X(6)  X(7)  X(8)  X(9)  X(10) \
    X(11) X(12) X(13) X(14) X(15) X(16) X(17) X(18) X(19) X(20) \
    X(21) X(22) X(23) X(24) X(25) X(26) X(27) X(28) X(29) X(30) \
    X(31) X(32) X(33) X(34) X(35) X(36) X(37) X(38) X(39) X(40)

#define DEF_STRUCT(N) \
    typedef struct { uint8_t b[N]; } s_##N##_t; \
    static VB_NOINLINE s_##N##_t step_##N(uint32_t pre, s_##N##_t in, uint32_t post) { \
        s_##N##_t out; \
        for (size_t i = 0; i < (N); i++) { \
            out.b[i] = (uint8_t)(in.b[i] ^ (uint8_t)(pre + (uint32_t)i) ^ (uint8_t)(post >> (i & 7u))); \
        } \
        return out; \
    } \
    static VB_NOINLINE uint32_t run_##N(uint32_t seed) { \
        uint32_t rng = seed; \
        s_##N##_t in; \
        for (size_t i = 0; i < (N); i++) { \
            in.b[i] = (uint8_t)vb_rng_next(&rng); \
        } \
        s_##N##_t out = step_##N(seed + 1u, in, seed ^ 0x55aa33ccu); \
        uint32_t h = (N); \
        for (size_t i = 0; i < (N); i++) { \
            vb_hash_u32(&h, out.b[i]); \
        } \
        return h; \
    }

FOR_EACH_SIZE(DEF_STRUCT)

typedef struct {
    uint8_t a;
    uint32_t b;
} mix1_t;

typedef struct {
    uint32_t a;
    uint64_t b;
} mix2_t;

typedef struct {
    uint16_t a;
    uint32_t b;
    uint16_t c;
    double d;
} mix3_t;

typedef struct {
    float x;
    double y;
    uint8_t z;
} mix4_t;

static VB_NOINLINE mix1_t f_mix1(uint8_t tag, mix1_t m, uint32_t k) {
    m.a = (uint8_t)(m.a ^ tag);
    m.b = m.b + k;
    return m;
}

static VB_NOINLINE mix2_t f_mix2(uint32_t tag, mix2_t m, uint64_t k) {
    m.a = m.a ^ tag;
    m.b = m.b + k;
    return m;
}

static VB_NOINLINE mix3_t f_mix3(mix3_t m, uint32_t k) {
    m.a = (uint16_t)(m.a + k);
    m.b = m.b ^ k;
    m.c = (uint16_t)(m.c ^ k);
    m.d = m.d + 0.5;
    return m;
}

static VB_NOINLINE mix4_t f_mix4(uint8_t tag, mix4_t m) {
    m.x = m.x + 1.5f;
    m.y = m.y - 2.25;
    m.z = (uint8_t)(m.z ^ tag);
    return m;
}

int main(void) {
    uint32_t seed = vb_u32(0x13572468u);
    uint32_t h = 0u;

#define CALL_STRUCT(N) vb_hash_u32(&h, run_##N(seed + (N) * 7u));
    FOR_EACH_SIZE(CALL_STRUCT)
#undef CALL_STRUCT

    vb_hex32_nl(h);

    mix1_t m1 = f_mix1((uint8_t)vb_u32(0x5au), (mix1_t){0x12u, vb_u32(0xdeadbeefu)}, vb_u32(17u));
    vb_hash_u32(&h, m1.a);
    vb_hash_u32(&h, m1.b);

    mix2_t m2 = f_mix2(vb_u32(0x33u), (mix2_t){vb_u32(0x11223344u), vb_u64(0x0123456789abcdefull)}, vb_u64(0x100000001ull));
    vb_hash_u32(&h, m2.a);
    vb_hash_u64(&h, m2.b);

    mix3_t m3 = f_mix3((mix3_t){(uint16_t)vb_u32(0x1234u), vb_u32(0x56789abcu), (uint16_t)vb_u32(0xdef0u), vb_in_f64(12.25)}, vb_u32(0x0f0fu));
    vb_hash_u32(&h, m3.a);
    vb_hash_u32(&h, m3.b);
    vb_hash_u32(&h, m3.c);
    vb_hash_u64(&h, vb_f64_bits(m3.d));

    mix4_t m4 = f_mix4((uint8_t)vb_u32(0x7eu), (mix4_t){vb_in_f32(3.25f), vb_in_f64(9.5), (uint8_t)vb_u32(0x41u)});
    vb_hash_u32(&h, vb_f32_bits(m4.x));
    vb_hash_u64(&h, vb_f64_bits(m4.y));
    vb_hash_u32(&h, m4.z);

    vb_hex32_nl(h);
    return 0;
}
