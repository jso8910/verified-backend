/* The small C library in tests/libc, compared with that of the host. */
#include "runtime.h"

#include <ctype.h>
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char text[80];

/* Prints a text and the length that a function returned for it. */
static void show(int length) {
    vb_puts(text);
    vb_putc('|');
    vb_hex32_nl((uint32_t)length);
}

#define SHOW(...) show(snprintf(text, sizeof text, __VA_ARGS__))

static int print_list(const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    int length = vsprintf(text, format, arguments);
    va_end(arguments);
    return length;
}

static void test_integers(void) {
    static const int numbers[] = {0, 1, -1, 42, -300, INT_MAX, INT_MIN};
    for (size_t i = 0; i < VB_ARRAY_LEN(numbers); i++) {
        int n = vb_i32(numbers[i]);
        unsigned u = (unsigned)n;
        SHOW("%d %i %u %x %X %o", n, n, u, u, u, u);
        SHOW("[%8d] [%-8d] [%08d] [%+d] [% d]", n, n, n, n, n);
        SHOW("[%.5d] [%8.3d] [%-8.3d] [%+.0d]", n, n, n, n);
        SHOW("[%#x] [%#X] [%#o] [%#10x] [%#010x]", u, u, u, u, u);
        SHOW("[%*d] [%-*d] [%.*d]", 9, n, 9, n, 4, n);
        SHOW("%hhd %hd %hhu %hu", (signed char)n, (short)n, (unsigned char)n,
             (unsigned short)n);
        long long wide = vb_i64((long long)n * 0x12345678);
        SHOW("%lld %llu %llx [%25lld]", wide, (unsigned long long)wide,
             (unsigned long long)wide, wide);
        SHOW("%zu %jd", (size_t)(u >> 1), (intmax_t)wide);
    }
}

static void test_text(void) {
    SHOW("%s|%10s|%-10s|%.2s|%10.2s|%c|%3c|%%", "text", "text", "text", "text",
         "text", 'x', 'y');
    SHOW("%s: %d", (char *)vb_ptr("a long text that does not fit in the buffer, "
                                  "because it has more than 80 characters"), 12345);
    char small[4];
    vb_hex32_nl((uint32_t)snprintf(small, sizeof small, "%d", vb_i32(123456)));
    vb_puts(small);
    vb_hex32_nl((uint32_t)snprintf(NULL, 0, "%s", "nothing"));
    show(print_list("%d %s", 7, "list"));
}

static void test_floating(void) {
    static const double numbers[] = {0.0, -0.0, 1.0,    0.1,      -2.5,     3.75,
                                     0.5, 1.5,  100000, 123.4567, 0.000125, 999.5};
    for (size_t i = 0; i < VB_ARRAY_LEN(numbers); i++) {
        double x = vb_in_f64(numbers[i]);
        SHOW("%f %.0f %.2f [%10.1f] [%-10.1f] [%010.1f] %g %.8g", x, x, x, x, x, x, x,
             x);
        vb_f64_nl(floor(x));
        vb_f64_nl(sqrt(fabs(x)));
        vb_f64_nl(sqrt(fabs(x) * 1e-3));
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(numbers); i++) {
        double x = vb_in_f64(numbers[i]), y = vb_in_f64(numbers[(5 * i + 3) % 12]);
        float a = vb_in_f32((float)x), b = vb_in_f32((float)y);
        vb_f64_nl(fmin(x, y) + fmax(x, y) * 3);
        vb_f32_nl(fminf(a, b) + fmaxf(a, b) * 3);
    }
    double nan = vb_in_f64(__builtin_nan(""));
    vb_f64_nl(fmin(nan, 2) + fmax(3, nan));
    vb_f32_nl(fminf((float)nan, 2) + fmaxf(3, (float)nan));
    vb_f64_nl(floor(-1e300));
    vb_f64_nl(floor(vb_in_f64(-0.25)));
    vb_f64_nl(sqrt(vb_in_f64(1.7e308)));
    vb_f64_nl(sqrt(vb_in_f64(2.3e-308)));
    vb_f64_nl(sqrt(vb_in_f64(-1)));
    /* `pow` is only right to some digits. */
    SHOW("%.6f", pow(vb_in_f64(32), 1.0 / 3));
    SHOW("%.6f", pow(vb_in_f64(0.3), vb_in_f64(-2.5)));
    SHOW("%.6f", pow(vb_in_f64(2), vb_in_f64(10)));
}

static int sign(int x) {
    return (x > 0) - (x < 0);
}

static void test_strings(void) {
    static const char *const words[] = {"", "a", "ab", "abc", "abd", "b", "\xff"};
    for (size_t i = 0; i < VB_ARRAY_LEN(words); i++) {
        const char *a = vb_ptr((void *)words[i]);
        for (size_t j = 0; j < VB_ARRAY_LEN(words); j++) {
            const char *b = vb_ptr((void *)words[j]);
            vb_putc((char)('1' + sign(strcmp(a, b))));
            vb_putc((char)('1' + sign(strncmp(a, b, 2))));
        }
        const char *found = strchr(a, 'b');
        vb_hex32(found ? (uint32_t)(found - a) : 99);
        vb_hex32((uint32_t)strspn(a, "ba"));
        found = strrchr(a, '\0');
        vb_hex32((uint32_t)(found - a));
        found = memchr(a, 'b', strlen(a));
        vb_hex32_nl(found ? (uint32_t)(found - a) : 99);
        memset(text, '#', sizeof text);
        strncpy(text, a, 2);
        text[6] = '\0';
        vb_puts(text + 2);
        strcpy(text, a);
        vb_puts(text);
        vb_putc('\n');
    }
    vb_puts(strrchr(vb_ptr("a/b/c"), '/'));
    vb_hex32_nl(strrchr(vb_ptr("abc"), '/') == NULL);
    for (int c = 0; c < 128; c++) {
        vb_putc((char)('0' + (isdigit(c) != 0) + 2 * (isxdigit(c) != 0)));
        vb_putc((char)('0' + (isspace(c) != 0) + 2 * (isprint(c) != 0)));
        vb_hex32_nl((uint32_t)tolower(c));
    }
}

static int compare(const void *a, const void *b) {
    const int *x = a, *y = b;
    return (*x > *y) - (*x < *y);
}

static void test_memory(void) {
    int *numbers = malloc(20 * sizeof *numbers);
    int *zeros = calloc(20, sizeof *zeros);
    uint32_t state = 5, sum = 0;
    for (int i = 0; i < 20; i++) {
        numbers[i] = (int)vb_rng_next(&state);
        sum |= (uint32_t)zeros[i];
        zeros[i] = -1;
    }
    numbers = realloc(numbers, 40 * sizeof *numbers);
    for (int i = 20; i < 40; i++) {
        numbers[i] = i % 3;
    }
    vb_hex32_nl(sum | (uint32_t)((uintptr_t)numbers % _Alignof(max_align_t)));
    qsort(numbers, 40, sizeof *numbers, compare);
    for (int i = 0; i < 40; i++) {
        vb_hex32_nl((uint32_t)numbers[i]);
    }
    free(numbers);
    free(zeros);
    vb_hex32_nl((uint32_t)abs(vb_i32(-5)));
}

int main(void) {
    test_integers();
    test_text();
    test_floating();
    test_strings();
    test_memory();
    exit(0);
}
