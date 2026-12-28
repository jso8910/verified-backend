/* Integer (8x8 wrapping uint32_t) and double (4x4) matrix multiplication. */
#include "runtime.h"

#define N8 8u
#define N4 4u

static VB_NOINLINE void matmul_u32(
    uint32_t out[N8][N8], const uint32_t a[N8][N8], const uint32_t b[N8][N8]) {
    for (size_t i = 0; i < N8; i++) {
        for (size_t j = 0; j < N8; j++) {
            uint32_t sum = 0u;
            for (size_t k = 0; k < N8; k++) {
                sum += a[i][k] * b[k][j];
            }
            out[i][j] = sum;
        }
    }
}

static VB_NOINLINE void matmul_f64(
    double out[N4][N4], const double a[N4][N4], const double b[N4][N4]) {
    for (size_t i = 0; i < N4; i++) {
        for (size_t j = 0; j < N4; j++) {
            double sum = 0.0;
            for (size_t k = 0; k < N4; k++) {
                sum += a[i][k] * b[k][j];
            }
            out[i][j] = sum;
        }
    }
}

int main(void) {
    uint32_t a[N8][N8], b[N8][N8], c[N8][N8];
    uint32_t ab[N8][N8], bc[N8][N8], ab_c[N8][N8], a_bc[N8][N8];
    uint32_t rng = vb_u32(0x76543210u);

    for (size_t i = 0; i < N8; i++) {
        for (size_t j = 0; j < N8; j++) {
            a[i][j] = vb_rng_next(&rng);
            b[i][j] = vb_rng_next(&rng);
            c[i][j] = vb_rng_next(&rng);
        }
    }

    matmul_u32(ab, a, b);
    matmul_u32(ab_c, ab, c);
    matmul_u32(bc, b, c);
    matmul_u32(a_bc, a, bc);

    uint32_t h = 0u;
    bool eq = true;
    for (size_t i = 0; i < N8; i++) {
        for (size_t j = 0; j < N8; j++) {
            vb_hash_u32(&h, ab_c[i][j]);
            if (ab_c[i][j] != a_bc[i][j]) {
                eq = false;
            }
        }
    }
    vb_hex32_nl(h);
    vb_hex32_nl(eq ? 1u : 0u);

    double da[N4][N4], db[N4][N4], dc[N4][N4];
    for (size_t i = 0; i < N4; i++) {
        for (size_t j = 0; j < N4; j++) {
            int32_t ia = (int32_t)(vb_rng_next(&rng) & 15u) - 8;
            int32_t ib = (int32_t)(vb_rng_next(&rng) & 15u) - 8;
            da[i][j] = vb_in_f64((double)ia * 0.25);
            db[i][j] = vb_in_f64((double)ib * 0.5);
        }
    }
    matmul_f64(dc, da, db);

    uint32_t hd = 0u;
    for (size_t i = 0; i < N4; i++) {
        for (size_t j = 0; j < N4; j++) {
            vb_hash_u64(&hd, vb_f64_bits(dc[i][j]));
        }
    }
    vb_hex32_nl(hd);
    return 0;
}
