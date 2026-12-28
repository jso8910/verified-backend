/* Bit-fields with explicit signed int and unsigned int types.
 * Members are accessed only by name, never through raw bytes or layout assumptions. */
#include "runtime.h"

typedef struct {
    unsigned int u1 : 1;
    unsigned int u2 : 2;
    unsigned int u3 : 3;
    unsigned int : 3;
    unsigned int u5 : 5;
    unsigned int u7 : 7;
    unsigned int u8 : 8;
    unsigned int : 0;
    unsigned int u9 : 9;
    unsigned int u15 : 15;
    unsigned int u16 : 16;
    unsigned int u17 : 17;
    unsigned int u23 : 23;
    unsigned int u31 : 31;
    unsigned int u32 : 32;
} ubf_t;

typedef struct {
    signed int s2 : 2;
    signed int s3 : 3;
    signed int s5 : 5;
    signed int s8 : 8;
    signed int s9 : 9;
    signed int s16 : 16;
    signed int s17 : 17;
    signed int s31 : 31;
    signed int s32 : 32;
} sbf_t;

static VB_NOINLINE ubf_t mutate_u(ubf_t x, uint32_t k) {
    x.u1 += k;
    x.u2 += k;
    x.u3 += k;
    x.u5 += k;
    x.u7 += k;
    x.u8 += k;
    x.u9 += k;
    x.u15 += k;
    x.u16 += k;
    x.u17 += k;
    x.u23 += k;
    x.u31 += k;
    x.u32 += k;
    return x;
}

static VB_NOINLINE void hash_u(uint32_t *h, ubf_t x) {
    vb_hash_u32(h, x.u1);
    vb_hash_u32(h, x.u2);
    vb_hash_u32(h, x.u3);
    vb_hash_u32(h, x.u5);
    vb_hash_u32(h, x.u7);
    vb_hash_u32(h, x.u8);
    vb_hash_u32(h, x.u9);
    vb_hash_u32(h, x.u15);
    vb_hash_u32(h, x.u16);
    vb_hash_u32(h, x.u17);
    vb_hash_u32(h, x.u23);
    vb_hash_u32(h, x.u31);
    vb_hash_u32(h, x.u32);
}

static VB_NOINLINE sbf_t flip_s(sbf_t x) {
    x.s2 = (signed int)-1;
    x.s3 = (signed int)-4;
    x.s5 = (signed int)-16;
    x.s8 = (signed int)-128;
    x.s9 = (signed int)-256;
    x.s16 = (signed int)-32768;
    x.s17 = (signed int)-65536;
    x.s31 = (signed int)-1073741824;
    x.s32 = INT32_MIN;
    return x;
}

static VB_NOINLINE void hash_s(uint32_t *h, sbf_t x) {
    vb_hash_u32(h, (uint32_t)(int32_t)x.s2);
    vb_hash_u32(h, (uint32_t)(int32_t)x.s3);
    vb_hash_u32(h, (uint32_t)(int32_t)x.s5);
    vb_hash_u32(h, (uint32_t)(int32_t)x.s8);
    vb_hash_u32(h, (uint32_t)(int32_t)x.s9);
    vb_hash_u32(h, (uint32_t)(int32_t)x.s16);
    vb_hash_u32(h, (uint32_t)(int32_t)x.s17);
    vb_hash_u32(h, (uint32_t)(int32_t)x.s31);
    vb_hash_u32(h, (uint32_t)(int32_t)x.s32);
}

int main(void) {
    uint32_t h = 0x1a2b3c4du;
    ubf_t u = {1u, 3u, 7u, 31u, 127u, 255u, 511u, 32767u, 65535u, 131071u, 0x7fffffu, 0x7fffffffu, 0xffffffffu};
    for (uint32_t i = 0; i < 6u; i++) {
        u = mutate_u(u, vb_u32(i * 19u + 1u));
        hash_u(&h, u);
    }

    sbf_t s = {1, 3, 15, 127, 255, 32767, 65535, 1073741823, INT32_MAX};
    hash_s(&h, s);
    sbf_t arr[2];
    arr[0] = flip_s(s);
    arr[1] = s;
    hash_s(&h, arr[0]);
    hash_s(&h, arr[1]);

    vb_hex32_nl(h);
    return 0;
}
