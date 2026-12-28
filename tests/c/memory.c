/* Loads and stores of all widths with sign/zero extension and large offsets. */
#include "runtime.h"

/* Kept static so the large buffer does not sit on the stack. */
static uint64_t g_u64[8800]; /* ~70.4 KiB, aligned to 8 bytes */
static int64_t g_s64[8800];
static uint32_t g_u32[17600];
static int32_t g_s32[17600];
static uint16_t g_u16[35200];
static int16_t g_s16[35200];
static uint8_t g_u8[70400];
static int8_t g_s8[70400];

static VB_NOINLINE uint32_t load_large_u8(const uint8_t *p) {
    return (uint32_t)p[0] + p[1] + p[127] + p[128] + p[255] + p[256] +
           p[2047] + p[2048] + p[4095] + p[4096] + p[32767] + p[32768] +
           p[65535] + p[65536] + p[70399];
}

static VB_NOINLINE int32_t load_large_s8(const int8_t *p) {
    return (int32_t)p[0] + p[1] + p[127] + p[128] + p[255] + p[256] +
           p[2047] + p[2048] + p[4095] + p[4096] + p[32767] + p[32768] +
           p[65535] + p[65536] + p[70399];
}

static VB_NOINLINE uint32_t load_large_u16(const uint16_t *p) {
    return (uint32_t)p[0] + p[63] + p[64] + p[1023] + p[1024] +
           p[2047] + p[2048] + p[16383] + p[16384] + p[32767] + p[32768] +
           p[35199];
}

static VB_NOINLINE int32_t load_large_s16(const int16_t *p) {
    return (int32_t)p[0] + p[63] + p[64] + p[1023] + p[1024] +
           p[2047] + p[2048] + p[16383] + p[16384] + p[32767] + p[32768] +
           p[35199];
}

static VB_NOINLINE uint32_t load_neg_u32(const uint32_t *mid) {
    return mid[-1] ^ mid[-32] ^ mid[-512] ^ mid[-1024] ^ mid[-8192] ^
           mid[0] ^ mid[32] ^ mid[512] ^ mid[1024] ^ mid[8192];
}

static VB_NOINLINE uint64_t load_large_u64(const uint64_t *p) {
    return p[0] ^ p[15] ^ p[256] ^ p[512] ^ p[4096] ^ p[8192] ^ p[8799];
}

static VB_NOINLINE int64_t load_large_s64(const int64_t *p) {
    return p[0] ^ p[15] ^ p[256] ^ p[512] ^ p[4096] ^ p[8192] ^ p[8799];
}

int main(void) {
    static const size_t u8_idx[] = {
        0, 1, 127, 128, 255, 256, 2047, 2048, 4095, 4096,
        32767, 32768, 65535, 65536, 70399
    };
    static const size_t u16_idx[] = {
        0, 63, 64, 1023, 1024, 2047, 2048, 16383, 16384, 32767, 32768, 35199
    };
    static const size_t u32_idx[] = {
        0, 1, 31, 32, 512, 1024, 8192, 8768, 8800, 8832, 9312, 9824, 16992, 17599
    };
    static const size_t u64_idx[] = {0, 15, 256, 512, 4096, 8192, 8799};

    uint32_t rng = vb_u32(0x9e3779b1u);
    uint32_t h = 0x10203040u;

    for (size_t i = 0; i < VB_ARRAY_LEN(u8_idx); i++) {
        uint32_t r = vb_rng_next(&rng);
        g_u8[u8_idx[i]] = (uint8_t)(r | 0x80u);
        g_s8[u8_idx[i]] = (i & 1u) ? (int8_t)(-128 + (int32_t)(r & 0x7fu))
                                   : (int8_t)(r & 0x7fu);
    }
    vb_hash_u32(&h, load_large_u8(g_u8));
    vb_hash_u32(&h, (uint32_t)load_large_s8(g_s8));

    for (size_t i = 0; i < VB_ARRAY_LEN(u16_idx); i++) {
        uint32_t r = vb_rng_next(&rng);
        g_u16[u16_idx[i]] = (uint16_t)(r | 0x8000u);
        g_s16[u16_idx[i]] = (i & 1u) ? (int16_t)(-32768 + (int32_t)(r & 0x7fffu))
                                     : (int16_t)(r & 0x7fffu);
    }
    vb_hash_u32(&h, load_large_u16(g_u16));
    vb_hash_u32(&h, (uint32_t)load_large_s16(g_s16));

    for (size_t i = 0; i < VB_ARRAY_LEN(u32_idx); i++) {
        uint32_t r = vb_rng_next(&rng);
        g_u32[u32_idx[i]] = r;
        g_s32[u32_idx[i]] = (i & 1u) ? -(int32_t)(r & 0x7ffffffeu) - 1
                                     : (int32_t)(r & 0x7fffffffu);
    }
    vb_hash_u32(&h, load_neg_u32(&g_u32[8800]));
    vb_hash_u64(&h, (uint64_t)(int64_t)g_s32[8800]);
    vb_hash_u64(&h, (uint64_t)(int64_t)g_s32[8832]);

    for (size_t i = 0; i < VB_ARRAY_LEN(u64_idx); i++) {
        uint64_t hi = vb_rng_next(&rng);
        uint64_t lo = vb_rng_next(&rng);
        uint64_t val = (hi << 32) | lo;
        g_u64[u64_idx[i]] = val;
        g_s64[u64_idx[i]] = (i & 1u) ? -(int64_t)(val & 0x7ffffffffffffffeull) - 1ll
                                     : (int64_t)(val & 0x7fffffffffffffffull);
    }
    vb_hash_u64(&h, load_large_u64(g_u64));
    vb_hash_u64(&h, (uint64_t)load_large_s64(g_s64));

    vb_hex32_nl(h);
    return 0;
}
