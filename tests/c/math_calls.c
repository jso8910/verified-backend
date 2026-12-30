/* Built-in functions that become calls of the C library, with results that must
   be exact, also for infinities, NaN and the sign of 0. */
#include "runtime.h"

#include <math.h>

/* All NaN are the same, because C does not say which one a function returns. */
static void show(double x) {
    uint64_t bits;
    __builtin_memcpy(&bits, &x, sizeof bits);
    if (x != x) {
        bits = 0x7ff8000000000000ull;
    }
    vb_hex32((uint32_t)(bits >> 32));
    vb_hex32_nl((uint32_t)bits);
}

/* Nothing is known about the result, so that Clang does not calculate with it. */
static double hidden(double x) { return *(double *)vb_ptr(&x); }

static VB_NOINLINE void test_one(double x) {
    double whole;
    float whole_float;
    int exponent;
    show(__builtin_modf(x, &whole));
    show(whole);
    show(__builtin_modff((float)x, &whole_float));
    show(whole_float);
    if (x - x == 0) { /* C does not define the exponent of others. */
        show(__builtin_frexp(x, &exponent));
        vb_hex32_nl((uint32_t)exponent);
        show(__builtin_frexpf((float)x, &exponent));
        if ((float)x - (float)x == 0) {
            vb_hex32_nl((uint32_t)exponent);
        }
    }
    show(__builtin_canonicalize(x));
    show(__builtin_canonicalizef((float)x));
}

static VB_NOINLINE void test_two(double x, double y) {
    show(__builtin_elementwise_minimum(x, y));
    show(__builtin_elementwise_maximum(x, y));
    show(__builtin_elementwise_minimum((float)x, (float)y));
    show(__builtin_elementwise_maximum((float)x, (float)y));
}

int main(void) {
    static const double numbers[] = {
        0.0,  -0.0,    1.0,       -1.5,           2.75,
        1e20, -1e-310, 0x1p-1074, __builtin_inf(), -__builtin_inf(),
        1e39, __builtin_nan("")};
    for (size_t i = 0; i < VB_ARRAY_LEN(numbers); i++) {
        double x = hidden(numbers[i]);
        test_one(x);
        for (size_t j = 0; j < VB_ARRAY_LEN(numbers); j++) {
            test_two(x, hidden(numbers[j]));
        }
    }
    for (int n = -5; n < 6; n++) {
        show(__builtin_powi(hidden(2.0), vb_i32(n)));
        show(__builtin_powif((float)hidden(-0.5), vb_i32(n)));
    }
    return 0;
}
