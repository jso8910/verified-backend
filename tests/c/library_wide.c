/* Prints numbers of 64 bits with the small C library in tests/libc. This is apart from
   library.c, because Clang's own compiler for Lanai passes such arguments wrongly. */
#include "library.h"

#include <math.h>

static void test_integers(void) {
    static const int numbers[] = {0, 1, -1, 42, -300, INT_MAX, INT_MIN};
    for (size_t i = 0; i < VB_ARRAY_LEN(numbers); i++) {
        long long wide = vb_i64((long long)vb_i32(numbers[i]) * 0x12345678);
        SHOW("%lld %llu %llx [%25lld]", wide, (unsigned long long)wide,
             (unsigned long long)wide, wide);
        /* After one word, the ABI can leave a register or a word empty. */
        SHOW("%d %jd", numbers[i], (intmax_t)wide);
    }
}

static void test_floating(void) {
    static const double numbers[] = {0.0, -0.0, 1.0,    0.1,      -2.5,     3.75,
                                     0.5, 1.5,  100000, 123.4567, 0.000125, 999.5};
    for (size_t i = 0; i < VB_ARRAY_LEN(numbers); i++) {
        double x = vb_in_f64(numbers[i]);
        SHOW("%f %.0f %.2f [%10.1f] [%-10.1f] [%010.1f] %g %.8g", x, x, x, x, x, x, x,
             x);
    }
    /* `pow` is only right to some digits. */
    SHOW("%.6f", pow(vb_in_f64(32), 1.0 / 3));
    SHOW("%.6f", pow(vb_in_f64(0.3), vb_in_f64(-2.5)));
    SHOW("%.6f", pow(vb_in_f64(2), vb_in_f64(10)));
}

int main(void) {
    test_integers();
    test_floating();
    return 0;
}
