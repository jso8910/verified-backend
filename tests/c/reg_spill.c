/* High register pressure: many live 32-bit and 64-bit variables across calls. */
#include "runtime.h"

static VB_NOINLINE uint32_t clobber(uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
    uint32_t t0 = a ^ vb_rotl32(b, 7);
    uint32_t t1 = c + vb_rotr32(d, 5);
    uint32_t t2 = (t0 + t1) ^ 0x9e3779b9u;
    uint32_t t3 = vb_rotl32(t2, 13) + a;
    return t0 ^ t1 ^ t2 ^ t3;
}

static VB_NOINLINE uint32_t spill_u32(uint32_t seed) {
    uint32_t v00 = vb_u32(seed + 0u),  v01 = vb_u32(seed + 1u);
    uint32_t v02 = vb_u32(seed + 2u),  v03 = vb_u32(seed + 3u);
    uint32_t v04 = vb_u32(seed + 4u),  v05 = vb_u32(seed + 5u);
    uint32_t v06 = vb_u32(seed + 6u),  v07 = vb_u32(seed + 7u);
    uint32_t v08 = vb_u32(seed + 8u),  v09 = vb_u32(seed + 9u);
    uint32_t v10 = vb_u32(seed + 10u), v11 = vb_u32(seed + 11u);
    uint32_t v12 = vb_u32(seed + 12u), v13 = vb_u32(seed + 13u);
    uint32_t v14 = vb_u32(seed + 14u), v15 = vb_u32(seed + 15u);
    uint32_t v16 = vb_u32(seed + 16u), v17 = vb_u32(seed + 17u);
    uint32_t v18 = vb_u32(seed + 18u), v19 = vb_u32(seed + 19u);
    uint32_t v20 = vb_u32(seed + 20u), v21 = vb_u32(seed + 21u);
    uint32_t v22 = vb_u32(seed + 22u), v23 = vb_u32(seed + 23u);

    uint32_t c0 = clobber(v00, v06, v12, v18);
    uint32_t c1 = clobber(v01, v07, v13, v19);
    uint32_t c2 = clobber(v02, v08, v14, v20);

    v00 += v23 ^ c0; v01 += v22 ^ c1; v02 += v21 ^ c2; v03 += v20 ^ c0;
    v04 += v19 ^ c1; v05 += v18 ^ c2; v06 += v17 ^ c0; v07 += v16 ^ c1;
    v08 += v15 ^ c2; v09 += v14 ^ c0; v10 += v13 ^ c1; v11 += v12 ^ c2;

    uint32_t c3 = clobber(v03, v09, v15, v21);
    uint32_t c4 = clobber(v04, v10, v16, v22);

    uint32_t h = c3 ^ c4;
    vb_hash_u32(&h, v00); vb_hash_u32(&h, v01); vb_hash_u32(&h, v02); vb_hash_u32(&h, v03);
    vb_hash_u32(&h, v04); vb_hash_u32(&h, v05); vb_hash_u32(&h, v06); vb_hash_u32(&h, v07);
    vb_hash_u32(&h, v08); vb_hash_u32(&h, v09); vb_hash_u32(&h, v10); vb_hash_u32(&h, v11);
    vb_hash_u32(&h, v12); vb_hash_u32(&h, v13); vb_hash_u32(&h, v14); vb_hash_u32(&h, v15);
    vb_hash_u32(&h, v16); vb_hash_u32(&h, v17); vb_hash_u32(&h, v18); vb_hash_u32(&h, v19);
    vb_hash_u32(&h, v20); vb_hash_u32(&h, v21); vb_hash_u32(&h, v22); vb_hash_u32(&h, v23);
    return h;
}

static VB_NOINLINE uint32_t spill_u64(uint64_t seed) {
    uint64_t w0 = vb_u64(seed + 0x101ull), w1 = vb_u64(seed + 0x202ull);
    uint64_t w2 = vb_u64(seed + 0x303ull), w3 = vb_u64(seed + 0x404ull);
    uint64_t w4 = vb_u64(seed + 0x505ull), w5 = vb_u64(seed + 0x606ull);
    uint64_t w6 = vb_u64(seed + 0x707ull), w7 = vb_u64(seed + 0x808ull);
    uint64_t w8 = vb_u64(seed + 0x909ull), w9 = vb_u64(seed + 0xa0aull);
    uint64_t w10 = vb_u64(seed + 0xb0bull), w11 = vb_u64(seed + 0xc0cull);

    uint32_t c = clobber((uint32_t)w0, (uint32_t)(w3 >> 32), (uint32_t)w6, (uint32_t)(w9 >> 32));
    uint64_t m = ((uint64_t)c << 32) | (uint64_t)(~c);

    uint32_t h = c;
    vb_hash_u64(&h, w0 ^ w11 ^ m);
    vb_hash_u64(&h, w1 + w10);
    vb_hash_u64(&h, w2 ^ w9);
    vb_hash_u64(&h, w3 + w8 + m);
    vb_hash_u64(&h, w4 ^ w7);
    vb_hash_u64(&h, w5 + w6);
    vb_hash_u64(&h, w0 + w5 + w10);
    vb_hash_u64(&h, w1 ^ w6 ^ w11);
    vb_hash_u64(&h, w2 + w7 + w8);
    vb_hash_u64(&h, w3 ^ w4 ^ w9);
    return h;
}

int main(void) {
    uint32_t h = 0u;
    vb_hash_u32(&h, spill_u32(vb_u32(0x13579bdfu)));
    vb_hash_u32(&h, spill_u64(vb_u64(0x0123456789abcdefull)));
    vb_hex32_nl(h);
    return 0;
}
