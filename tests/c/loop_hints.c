/* Loops with hints for the compiler. They ask it to calculate several rounds at once,
   which our compilers do not do. The host and Clang's own compiler for Lanai could follow
   them and round differently, so they do not see them. */
#include "runtime.h"

#if defined(VB_HOST) || defined(__lanai__)
#define HINT(text)
#else
#define HINT(text) _Pragma(#text)
#endif

/* The order matters: the small numbers are lost if they are added to a large one. */
static float volatile floats[] = {1e8f, 1, -1e8f, 1, 3, 1e8f, 5, -1e8f, 7};
static double volatile doubles[] = {1e17, 1, -1e17, 1, 3, 1e17, 5, -1e17, 7};

__attribute__((noinline)) static float interleaved(const float *a, int n) {
    float sum = 0;
    HINT(clang loop vectorize(enable) interleave_count(2))
    for (int i = 0; i < n; i++) {
        sum += a[i];
    }
    return sum;
}

__attribute__((noinline)) static double wide_sum(const double *a, int n) {
    double sum = 0;
    HINT(clang loop vectorize_width(4) interleave(enable))
    for (int i = 0; i < n; i++) {
        sum += a[i];
    }
    return sum;
}

__attribute__((noinline)) static void add(int *restrict to, const int *restrict a, int n) {
    HINT(clang loop vectorize_width(4))
    for (int i = 0; i < n; i++) {
        to[i] += a[i];
    }
}

__attribute__((noinline)) static int scale(short *restrict a, int factor, int n) {
    int most = 0;
    HINT(clang loop vectorize(assume_safety) vectorize_width(8))
    for (int i = 0; i < n; i++) {
        a[i] = (short)(a[i] * factor);
        most = a[i] > most ? a[i] : most;
    }
    return most;
}

int main(void) {
    float f[9];
    double d[9];
    for (int i = 0; i < 9; i++) {
        f[i] = floats[i];
        d[i] = doubles[i];
    }
    for (int n = 0; n <= 9; n++) {
        vb_f32_nl(interleaved(f, n));
        vb_f64_nl(wide_sum(d, n));
    }
    int a[37], b[37];
    short c[37];
    uint32_t state = 9;
    for (int i = 0; i < 37; i++) {
        a[i] = (int)(vb_rng_next(&state) >> 2);
        b[i] = (int)(vb_rng_next(&state) >> 2);
        c[i] = (short)(vb_rng_next(&state) % 100);
    }
    add(a, b, vb_i32(37));
    vb_hex32_nl((uint32_t)scale(c, vb_i32(-7), 11));
    vb_hex32_nl((uint32_t)scale(c, vb_i32(3), 37));
    for (int i = 0; i < 37; i++) {
        vb_hex32_nl((uint32_t)a[i]);
        vb_hex32_nl((uint32_t)c[i]);
    }
    return 0;
}
