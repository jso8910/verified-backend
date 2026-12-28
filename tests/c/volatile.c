/* Volatile variables, struct fields, pointers, and updates across calls. */
#include "runtime.h"

typedef struct {
    volatile uint8_t u8;
    volatile int8_t s8;
    volatile uint16_t u16;
    volatile int16_t s16;
    volatile uint32_t u32;
    volatile int32_t s32;
    volatile uint64_t u64;
    volatile int64_t s64;
    volatile float f32;
    volatile double f64;
} vbag_t;

static volatile uint32_t g_v32 = 0x12345678u;
static volatile uint64_t g_v64 = 0x0123456789abcdefull;

static VB_NOINLINE void mutate_v(volatile uint32_t *p, vbag_t *bag, uint32_t k) {
    *p = (*p ^ k) + 17u;
    bag->u8 = (uint8_t)(bag->u8 + k);
    bag->s8 = (int8_t)(-5 - (int32_t)(k & 31u));
    bag->u16 = (uint16_t)(bag->u16 ^ (k << 3));
    bag->s16 = (int16_t)(-1000 + (int32_t)(k & 255u));
    bag->u32 = bag->u32 + k;
    bag->s32 = -100000 + (int32_t)(k & 0xffffu);
    bag->u64 = bag->u64 ^ ((uint64_t)k << 32 | k);
    bag->s64 = -0x100000001ll - (int64_t)k;
    bag->f32 = bag->f32 + 0.5f;
    bag->f64 = bag->f64 - 0.25;
}

int main(void) {
    vbag_t bag = {
        0xfeu, -12, 0xabcd, -3000, 0xdeadbeefu, -777,
        0xfedcba9876543210ull, -0x200000002ll, 1.5f, 8.75
    };
    uint32_t local_data = 0x55aa55aau;
    uint32_t *volatile vp = &local_data;

    uint32_t h = 0u;
    for (volatile uint32_t i = 0; i < 6u; i++) {
        uint32_t a = g_v32;
        uint32_t b = g_v32;
        vb_hash_u32(&h, a ^ b);
        mutate_v(&g_v32, &bag, i + 1u);
        vb_hash_u32(&h, g_v32);
        vb_hash_u64(&h, g_v64);
        g_v64 = g_v64 + ((uint64_t)g_v32 << 1);

        vb_hash_u32(&h, bag.u8);
        vb_hash_u32(&h, (uint32_t)(int32_t)bag.s8);
        vb_hash_u32(&h, bag.u16);
        vb_hash_u32(&h, (uint32_t)(int32_t)bag.s16);
        vb_hash_u32(&h, bag.u32);
        vb_hash_u32(&h, (uint32_t)bag.s32);
        vb_hash_u64(&h, bag.u64);
        vb_hash_u64(&h, (uint64_t)bag.s64);
        vb_hash_u32(&h, vb_f32_bits(bag.f32));
        vb_hash_u64(&h, vb_f64_bits(bag.f64));

        *vp = *vp ^ (i * 0x1111u);
        vb_hash_u32(&h, *vp);
    }

    vb_hex32_nl(h);
    return 0;
}
