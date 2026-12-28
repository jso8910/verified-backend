/* Materializing constants of every magnitude and every single-bit mask. */
#include "runtime.h"

#define MIX32(h, x, c) do { \
    vb_hash_u32(&(h), (c)); \
    vb_hash_u32(&(h), (x) + (c)); \
    vb_hash_u32(&(h), (x) - (c)); \
    vb_hash_u32(&(h), (x) ^ (c)); \
    vb_hash_u32(&(h), (x) & (c)); \
    vb_hash_u32(&(h), (x) | (c)); \
    vb_hash_u32(&(h), ((x) == (c)) ? 1u : 0u); \
} while (0)

#define MIX64(h, x, c) do { \
    vb_hash_u64(&(h), (c)); \
    vb_hash_u64(&(h), (x) + (c)); \
    vb_hash_u64(&(h), (x) ^ (c)); \
} while (0)

#define BIT32(k) MIX32(h, x, 1u << (k)); MIX32(h, x, ~(1u << (k)))
#define BIT64(k) MIX64(h, y, 1ull << (k))

#define B8_32(base) \
    BIT32((base) + 0); BIT32((base) + 1); BIT32((base) + 2); BIT32((base) + 3); \
    BIT32((base) + 4); BIT32((base) + 5); BIT32((base) + 6); BIT32((base) + 7)

#define B8_64(base) \
    BIT64((base) + 0); BIT64((base) + 1); BIT64((base) + 2); BIT64((base) + 3); \
    BIT64((base) + 4); BIT64((base) + 5); BIT64((base) + 6); BIT64((base) + 7)

static VB_NOINLINE uint32_t ret_c32(uint32_t sel) {
    switch (sel) {
    case 0: return 0u;
    case 1: return 1u;
    case 2: return 0xffffffffu;
    case 3: return 0x7fu;
    case 4: return 0x80u;
    case 5: return 0xffu;
    case 6: return 0x100u;
    case 7: return 0x7ffu;
    case 8: return 0x800u;
    case 9: return 0xfffu;
    case 10: return 0x1000u;
    case 11: return 0x7fffu;
    case 12: return 0x8000u;
    case 13: return 0xffffu;
    case 14: return 0x10000u;
    case 15: return 0x7ffffu;
    case 16: return 0x80000u;
    case 17: return 0x12345678u;
    case 18: return 0xdeadbeefu;
    case 19: return 0x7fffffffu;
    case 20: return 0x80000000u;
    case 21: return 0xaaaaaaaau;
    case 22: return 0x55555555u;
    default: return 0xcafebabeu;
    }
}

int main(void) {
    uint32_t x = vb_u32(0x13579bdfu);
    uint64_t y = vb_u64(0x0123456789abcdefull);
    uint32_t h = 0x7f3a1c9bu;

    B8_32(0);
    B8_32(8);
    B8_32(16);
    B8_32(24);
    vb_hex32_nl(h);

    B8_64(0);
    B8_64(8);
    B8_64(16);
    B8_64(24);
    B8_64(32);
    B8_64(40);
    B8_64(48);
    B8_64(56);
    vb_hex32_nl(h);

    for (uint32_t i = 0; i < 24u; i++) {
        uint32_t c = ret_c32(vb_u32(i));
        vb_hash_u32(&h, c);
        vb_hash_u32(&h, x ^ c);
    }
    MIX32(h, x, 0x0000007fu);
    MIX32(h, x, 0x00000080u);
    MIX32(h, x, 0x000007ffu);
    MIX32(h, x, 0x00000800u);
    MIX32(h, x, 0x00007fffu);
    MIX32(h, x, 0x00008000u);
    MIX32(h, x, 0x000fffffu);
    MIX32(h, x, 0x00100000u);
    MIX32(h, x, 0x12345678u);
    MIX32(h, x, 0xdeadbeefu);
    MIX64(h, y, 0x000000007fffffffull);
    MIX64(h, y, 0x0000000080000000ull);
    MIX64(h, y, 0x0000000100000000ull);
    MIX64(h, y, 0x0123456789abcdefull);
    MIX64(h, y, 0xfedcba9876543210ull);
    MIX64(h, y, 0xffffffffffffffffull);
    vb_hex32_nl(h);

    return 0;
}
