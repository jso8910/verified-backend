/* Variable-length arrays (1D, byte-sized, 2D) and __builtin_alloca. */
#include "runtime.h"

static VB_NOINLINE uint32_t touch_bytes(uint8_t *p, size_t n, uint32_t seed) {
    uint32_t rng = seed;
    for (size_t i = 0; i < n; i++) {
        p[i] = (uint8_t)vb_rng_next(&rng);
    }
    uint32_t h = (uint32_t)n;
    for (size_t i = 0; i < n; i++) {
        vb_hash_u32(&h, p[i]);
    }
    return h;
}

static VB_NOINLINE uint32_t test_vla(size_t n, size_t m, uint32_t seed) {
    uint32_t a[n];
    uint8_t b[m];
    uint32_t rng = seed;

    for (size_t i = 0; i < n; i++) {
        a[i] = vb_rng_next(&rng);
    }
    uint32_t h = (uint32_t)sizeof(a);
    vb_hash_u32(&h, (uint32_t)sizeof(b));

    /* Keep both VLAs alive across a call and a nested VLA. */
    vb_hash_u32(&h, touch_bytes(b, m, seed ^ 0x55u));
    {
        uint32_t inner[m + 3u];
        for (size_t i = 0; i < m + 3u; i++) {
            inner[i] = a[i % n] ^ (uint32_t)i;
        }
        vb_hash_u32(&h, inner[0] ^ inner[m + 2u]);
    }

    for (size_t i = 0; i < n; i++) {
        vb_hash_u32(&h, a[i]);
    }
    for (size_t i = 0; i < m; i++) {
        vb_hash_u32(&h, b[i]);
    }
    return h;
}

static VB_NOINLINE uint32_t test_vla_2d(size_t rows, size_t cols, uint32_t seed) {
    uint32_t mat[rows][cols];
    uint32_t rng = seed;
    for (size_t r = 0; r < rows; r++) {
        for (size_t c = 0; c < cols; c++) {
            mat[r][c] = vb_rng_next(&rng);
        }
    }
    uint32_t h = (uint32_t)sizeof(mat);
    for (size_t r = 0; r < rows; r++) {
        for (size_t c = 0; c < cols; c++) {
            vb_hash_u32(&h, mat[r][c]);
        }
    }
    return h;
}

static VB_NOINLINE uint32_t test_alloca(size_t n1, size_t n2, uint32_t seed) {
    uint8_t *p1 = (uint8_t *)__builtin_alloca(n1);
    uint32_t h = touch_bytes(p1, n1, seed);
    uint8_t *p2 = (uint8_t *)__builtin_alloca(n2);
    vb_hash_u32(&h, touch_bytes(p2, n2, seed ^ 0xa5a5u));
    for (size_t i = 0; i < n1; i++) {
        vb_hash_u32(&h, p1[i]);
    }
    for (size_t i = 0; i < n2; i++) {
        vb_hash_u32(&h, p2[i]);
    }
    return h;
}

int main(void) {
    static const size_t sizes[] = {1, 7, 16, 65, 257, 1025};
    static const size_t odd_bytes[] = {3, 5, 13, 31};
    static const size_t alloc_sizes[] = {1, 5, 16, 63, 256, 1024};

    uint32_t h = 0x99887766u;
    for (size_t i = 0; i < VB_ARRAY_LEN(sizes); i++) {
        size_t n = vb_u32((uint32_t)sizes[i]);
        size_t m = vb_u32((uint32_t)odd_bytes[i % VB_ARRAY_LEN(odd_bytes)]);
        vb_hash_u32(&h, test_vla(n, m, (uint32_t)(i + 1u) * 0x1111u));
    }

    vb_hash_u32(&h, test_vla_2d(vb_u32(5u), vb_u32(7u), vb_u32(0x4321u)));
    vb_hash_u32(&h, test_vla_2d(vb_u32(9u), vb_u32(3u), vb_u32(0x8765u)));

    for (size_t i = 0; i < VB_ARRAY_LEN(alloc_sizes); i++) {
        size_t n1 = vb_u32((uint32_t)alloc_sizes[i]);
        size_t n2 = vb_u32((uint32_t)alloc_sizes[VB_ARRAY_LEN(alloc_sizes) - 1u - i]);
        vb_hash_u32(&h, test_alloca(n1, n2, (uint32_t)(i + 3u) * 0x2222u));
    }

    vb_hex32_nl(h);
    return 0;
}
