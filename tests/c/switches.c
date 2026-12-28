/* Switch statements: dense, offset base, holes, sparse, 64-bit, and fallthrough. */
#include "runtime.h"

#ifdef __clang__
#define VB_FALLTHROUGH __attribute__((fallthrough))
#else
#define VB_FALLTHROUGH
#endif

static VB_NOINLINE uint32_t sw_dense(uint32_t x) {
    switch (x) {
    case 0:  return 0x101u;
    case 1:  return 0x202u;
    case 2:  return 0x303u;
    case 3:  return 0x404u;
    case 4:  return 0x505u;
    case 5:  return 0x606u;
    case 6:  return 0x707u;
    case 7:  return 0x808u;
    case 8:  return 0x909u;
    case 9:  return 0xa0au;
    case 10: return 0xb0bu;
    case 11: return 0xc0cu;
    case 12: return 0xd0du;
    case 13: return 0xe0eu;
    case 14: return 0xf0fu;
    case 15: return 0x1111u;
    default: return 0xdead0000u ^ x;
    }
}

static VB_NOINLINE uint32_t sw_holes(uint32_t x) {
    switch (x) {
    case 100: return 11u;
    case 101: return 22u;
    case 103: return 33u;
    case 106: return 44u;
    case 107: return 55u;
    case 110: return 66u;
    case 112: return 77u;
    case 115: return 88u;
    case 116: return 99u;
    case 119: return 111u;
    default:  return 999u + x;
    }
}

static VB_NOINLINE uint32_t sw_sparse(int32_t x) {
    switch (x) {
    case INT32_MIN:  return 0x1u;
    case -50000:     return 0x2u;
    case -1:         return 0x4u;
    case 0:          return 0x8u;
    case 7:          return 0x10u;
    case 1000:       return 0x20u;
    case 0x123456:   return 0x40u;
    case INT32_MAX:  return 0x80u;
    default:         return 0x80000000u ^ (uint32_t)x;
    }
}

static VB_NOINLINE uint32_t sw_u64(uint64_t x) {
    switch (x) {
    case 0ull:                    return 1u;
    case 1ull:                    return 2u;
    case 0xffffffffull:           return 3u;
    case 0x100000000ull:          return 4u;
    case 0x100000001ull:          return 5u;
    case 0x200000000ull:          return 6u;
    case 0x7fffffffffffffffull:   return 7u;
    case 0x8000000000000000ull:   return 8u;
    case 0xffffffffffffffffull:   return 9u;
    default:                      return (uint32_t)(x ^ (x >> 32)) | 0x100u;
    }
}

static VB_NOINLINE uint32_t sw_fallthrough(uint32_t x) {
    uint32_t acc = 0u;
    switch (x) {
    case 0:
        acc += 1u;
        VB_FALLTHROUGH;
    case 1:
        acc += 10u;
        VB_FALLTHROUGH;
    case 2:
        acc += 100u;
        break;
    case 3:
    case 4:
        acc += 1000u;
        VB_FALLTHROUGH;
    case 5:
        acc += 5000u;
        break;
    default:
        acc = 42u;
        break;
    }
    return acc;
}

int main(void) {
    uint32_t h = 0x0f1e2d3cu;

    for (uint32_t i = 0; i < 19u; i++) {
        vb_hash_u32(&h, sw_dense(vb_u32(i)));
    }
    for (uint32_t i = 99u; i <= 121u; i++) {
        vb_hash_u32(&h, sw_holes(vb_u32(i)));
    }

    static const int32_t sparse_in[] = {
        INT32_MIN, -50001, -50000, -1, 0, 1, 7, 1000, 0x123456, 0x123457, INT32_MAX
    };
    for (size_t i = 0; i < VB_ARRAY_LEN(sparse_in); i++) {
        vb_hash_u32(&h, sw_sparse(vb_i32(sparse_in[i])));
    }

    static const uint64_t u64_in[] = {
        0ull, 1ull, 2ull, 0xffffffffull, 0x100000000ull, 0x100000001ull,
        0x200000000ull, 0x200000001ull, 0x7fffffffffffffffull,
        0x8000000000000000ull, 0xffffffffffffffffull
    };
    for (size_t i = 0; i < VB_ARRAY_LEN(u64_in); i++) {
        vb_hash_u32(&h, sw_u64(vb_u64(u64_in[i])));
    }

    for (uint32_t i = 0; i < 8u; i++) {
        vb_hash_u32(&h, sw_fallthrough(vb_u32(i)));
    }

    vb_hex32_nl(h);
    return 0;
}
