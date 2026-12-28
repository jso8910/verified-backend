/* Unaligned accesses via memcpy and packed structures.
 * Only round-tripped typed values and named fields are checked, never byte order. */
#include "runtime.h"

typedef struct __attribute__((packed)) {
    uint8_t a;
    uint16_t b;
    uint8_t c;
    uint32_t d;
    uint8_t e;
    uint64_t f;
    uint16_t g;
} packed_rec_t;

static VB_NOINLINE packed_rec_t pack_make(uint32_t seed) {
    packed_rec_t r;
    r.a = (uint8_t)(seed & 0xffu);
    r.b = (uint16_t)((seed >> 8) & 0xffffu);
    r.c = (uint8_t)((seed >> 24) & 0xffu);
    r.d = seed ^ 0xa5a55a5au;
    r.e = (uint8_t)(seed ^ 0x3cu);
    r.f = ((uint64_t)seed << 32) | (uint64_t)(~seed);
    r.g = (uint16_t)((seed >> 4) ^ 0x1234u);
    return r;
}

static VB_NOINLINE void pack_hash(uint32_t *h, packed_rec_t r) {
    vb_hash_u32(h, r.a);
    vb_hash_u32(h, r.b);
    vb_hash_u32(h, r.c);
    vb_hash_u32(h, r.d);
    vb_hash_u32(h, r.e);
    vb_hash_u64(h, r.f);
    vb_hash_u32(h, r.g);
}

int main(void) {
    uint8_t buf[64];
    memset(buf, 0, sizeof buf);

    uint32_t rng = vb_u32(0x11223344u);
    uint32_t h = 0x55667788u;

    for (size_t off = 0; off < 16; off++) {
        uint16_t v16 = (uint16_t)vb_rng_next(&rng);
        uint32_t v32 = vb_rng_next(&rng);
        uint64_t v64 = ((uint64_t)vb_rng_next(&rng) << 32) | vb_rng_next(&rng);
        uint16_t o16;
        uint32_t o32;
        uint64_t o64;

        memcpy(buf + off, &v16, sizeof v16);
        memcpy(&o16, buf + off, sizeof o16);
        vb_hash_u32(&h, o16);
        vb_hash_u32(&h, (o16 == v16) ? 1u : 0u);

        memcpy(buf + off + 8, &v32, sizeof v32);
        memcpy(&o32, buf + off + 8, sizeof o32);
        vb_hash_u32(&h, o32);
        vb_hash_u32(&h, (o32 == v32) ? 1u : 0u);

        memcpy(buf + off + 24, &v64, sizeof v64);
        memcpy(&o64, buf + off + 24, sizeof o64);
        vb_hash_u64(&h, o64);
        vb_hash_u32(&h, (o64 == v64) ? 1u : 0u);
    }
    vb_hex32_nl(h);

    /* Packed array exercises non-power-of-two stride (19 bytes). */
    packed_rec_t recs[6];
    for (size_t i = 0; i < VB_ARRAY_LEN(recs); i++) {
        recs[i] = pack_make(vb_rng_next(&rng));
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(recs); i++) {
        packed_rec_t copy;
        memcpy(&copy, &recs[i], sizeof copy);
        pack_hash(&h, copy);
    }
    vb_hash_u32(&h, (uint32_t)sizeof(packed_rec_t));
    vb_hex32_nl(h);

    return 0;
}
