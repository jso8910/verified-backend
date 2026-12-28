/* Stack frames larger than 4 KiB, 64 KiB, and 200 KiB.
 * Called sequentially so peak stack stays around ~230 KiB (well below 900 KiB). */
#include "runtime.h"

static VB_NOINLINE uint32_t mix_many(
    uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3,
    uint32_t a4, uint32_t a5, uint32_t a6, uint32_t a7,
    uint32_t a8, uint32_t a9, uint32_t a10, uint32_t a11,
    uint32_t a12, uint32_t a13) {
    uint32_t h = 0x51a7c3e9u;
    vb_hash_u32(&h, a0); vb_hash_u32(&h, a1); vb_hash_u32(&h, a2); vb_hash_u32(&h, a3);
    vb_hash_u32(&h, a4); vb_hash_u32(&h, a5); vb_hash_u32(&h, a6); vb_hash_u32(&h, a7);
    vb_hash_u32(&h, a8); vb_hash_u32(&h, a9); vb_hash_u32(&h, a10); vb_hash_u32(&h, a11);
    vb_hash_u32(&h, a12); vb_hash_u32(&h, a13);
    return h;
}

static VB_NOINLINE uint32_t touch_buf(uint32_t *buf, size_t len, uint32_t seed) {
    uint32_t rng = seed;
    for (size_t i = 0; i < len; i += 64) {
        buf[i] = vb_rng_next(&rng);
    }
    buf[0] = seed ^ 1u;
    buf[len - 1] = seed ^ 2u;
    buf[len / 2] = seed ^ 3u;
    if (len > 1025) {
        buf[1023] = seed ^ 4u;
        buf[1024] = seed ^ 5u;
        buf[1025] = seed ^ 6u;
    }
    if (len > 16385) {
        buf[16383] = seed ^ 7u;
        buf[16384] = seed ^ 8u;
        buf[16385] = seed ^ 9u;
    }
    if (len > 51201) {
        buf[51199] = seed ^ 10u;
        buf[51200] = seed ^ 11u;
        buf[51201] = seed ^ 12u;
    }

    uint32_t h = seed;
    for (size_t i = 0; i < len; i += 64) {
        vb_hash_u32(&h, buf[i]);
    }
    return h;
}

static VB_NOINLINE uint32_t frame_5k(uint32_t seed) {
    uint32_t buf[1280]; /* 5 KiB */
    uint32_t h = touch_buf(buf, VB_ARRAY_LEN(buf), seed);
    vb_hash_u32(&h, buf[0] ^ buf[1024] ^ buf[1279]);
    return h;
}

static VB_NOINLINE uint32_t frame_70k(uint32_t seed) {
    uint32_t buf[17920]; /* 70 KiB */
    uint32_t h = touch_buf(buf, VB_ARRAY_LEN(buf), seed);
    vb_hash_u32(&h, buf[0] ^ buf[1024] ^ buf[16384] ^ buf[17919]);
    return h;
}

static VB_NOINLINE uint32_t frame_220k(uint32_t seed) {
    uint32_t buf[56320]; /* 220 KiB */
    uint32_t h = touch_buf(buf, VB_ARRAY_LEN(buf), seed);
    /* Exercise outgoing stack arguments combined with a >200 KiB local frame. */
    uint32_t m = mix_many(
        buf[0], buf[1023], buf[1024], buf[1025],
        buf[4096], buf[16383], buf[16384], buf[16385],
        buf[32768], buf[51199], buf[51200], buf[51201],
        buf[56256], buf[56319]);
    vb_hash_u32(&h, m);
    vb_hash_u32(&h, buf[0] ^ buf[16384] ^ buf[51200] ^ buf[56319]);
    return h;
}

int main(void) {
    uint32_t h = 0u;
    vb_hash_u32(&h, frame_5k(vb_u32(0x11111111u)));
    vb_hash_u32(&h, frame_70k(vb_u32(0x22222222u)));
    vb_hash_u32(&h, frame_220k(vb_u32(0x33333333u)));
    vb_hex32_nl(h);
    return 0;
}
