#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum { FRACTION = 52, BIAS = 1023 };

static uint64_t bits_of(double x) {
    uint64_t bits;
    memcpy(&bits, &x, sizeof bits);
    return bits;
}

static double from_bits(uint64_t bits) {
    double x;
    memcpy(&x, &bits, sizeof x);
    return x;
}

static int exponent_of(double x) {
    return (int)(bits_of(x) >> FRACTION & 0x7ff) - BIAS;
}

/* The compiler can call these four too. If one operand is not a number, the result
   is the other one. */
float fminf(float x, float y) { return x < y || y != y ? x : y; }
float fmaxf(float x, float y) { return x > y || y != y ? x : y; }
double fmin(double x, double y) { return x < y || y != y ? x : y; }
double fmax(double x, double y) { return x > y || y != y ? x : y; }

double floor(double x) {
    int exponent = exponent_of(x);
    if (exponent >= FRACTION || x == 0) {
        return x;
    }
    if (exponent < 0) {
        return x < 0 ? -1 : 0;
    }
    double whole = from_bits(bits_of(x) & -(UINT64_C(1) << (FRACTION - exponent)));
    return whole > x ? whole - 1 : whole;
}

/* Rounded to nearest. Numbers below the normal ones count as 0. */
double sqrt(double x) {
    int exponent = exponent_of(x);
    if (exponent == -BIAS) {
        return x < 0 ? -0.0 : x;
    }
    if (x < 0) {
        return __builtin_nan("");
    }
    if (exponent > BIAS) {
        return x;
    }
    uint64_t one = UINT64_C(1) << FRACTION;
    uint64_t number = (bits_of(x) & (one - 1)) | one;
    if (exponent & 1) {
        number <<= 1;
        exponent--;
    }
    /* One binary digit at a time, as by hand. The number has 54 bits, and as many
       zeros follow as the root needs. */
    uint64_t root = 0, rest = 0;
    for (int digit = 0; digit <= FRACTION; digit++) {
        rest = rest << 2 | (number >> FRACTION & 3);
        number = (number << 2) & (4 * one - 1);
        root <<= 1;
        if (rest > 2 * root) {
            rest -= 2 * root + 1;
            root++;
        }
    }
    root += rest > root;
    return from_bits(((uint64_t)(exponent / 2 + BIAS) << FRACTION) + (root - one));
}

/* Rounding twice is right here: a double has more than twice the bits of a float. */
float sqrtf(float x) {
    return (float)sqrt(x);
}

/* For positive numbers, and only right to about 12 digits. */
double pow(double x, double y) {
    const double ln2 = 0.6931471805599453;
    int exponent = exponent_of(x);
    if (exponent == -BIAS || exponent > BIAS || !(x > 0)) {
        abort();
    }
    double fraction = x / from_bits((uint64_t)(exponent + BIAS) << FRACTION);
    double s = (fraction - 1) / (fraction + 1);
    double logarithm = 0;
    for (int n = 27; n > 0; n -= 2) {
        logarithm = logarithm * s * s + 2.0 / n;
    }
    double power = y * (logarithm * s + exponent * ln2);
    double twos = floor(power / ln2);
    if (!(fabs(twos) < BIAS)) {
        abort();
    }
    double rest = power - twos * ln2;
    double result = 1;
    for (int n = 20; n > 0; n--) {
        result = 1 + result * rest / n;
    }
    return result * from_bits((uint64_t)((int)twos + BIAS) << FRACTION);
}

float modff(float x, float *whole) {
    double part;
    float rest = (float)modf(x, &part);
    *whole = (float)part;
    return rest;
}
double modf(double x, double *whole) {
    int exponent = exponent_of(x);
    uint64_t sign = bits_of(x) >> 63 << 63;
    if (exponent >= FRACTION) { /* also infinities and NaN */
        *whole = x;
        return x != x ? x : from_bits(sign);
    }
    uint64_t fraction = ((uint64_t)1 << FRACTION) - 1;
    *whole = exponent < 0 ? from_bits(sign)
                          : from_bits(bits_of(x) & ~(fraction >> exponent));
    double rest = x - *whole;
    return rest == 0 ? from_bits(sign) : rest;
}

float frexpf(float x, int *exponent) { return (float)frexp(x, exponent); }
double frexp(double x, int *exponent) {
    *exponent = 0;
    if (x == 0 || x != x || x - x != 0) {
        return x;
    }
    int scaled = 0;
    if (exponent_of(x) == -BIAS) { /* a subnormal number */
        x *= 0x1p64;
        scaled = 64;
    }
    *exponent = exponent_of(x) + 1 - scaled;
    uint64_t others = ~((uint64_t)(2 * BIAS + 1) << FRACTION);
    return from_bits((bits_of(x) & others) | (uint64_t)(BIAS - 1) << FRACTION);
}

/* Unlike fmin and fmax, these return NaN if an operand is NaN, and -0 is less
   than 0. */
double fminimum(double x, double y) {
    if (x != x || y != y) {
        return x + y;
    }
    return x < y || (x == y && bits_of(x) >> 63) ? x : y;
}
double fmaximum(double x, double y) {
    if (x != x || y != y) {
        return x + y;
    }
    return x > y || (x == y && !(bits_of(x) >> 63)) ? x : y;
}
float fminimumf(float x, float y) { return (float)fminimum(x, y); }
float fmaximumf(float x, float y) { return (float)fmaximum(x, y); }

int canonicalize(double *result, const double *x) {
    uint64_t quiet = (uint64_t)1 << (FRACTION - 1);
    *result = *x != *x ? from_bits(bits_of(*x) | quiet) : *x;
    return 0;
}
int canonicalizef(float *result, const float *x) {
    *result = *x != *x ? *x + *x : *x;
    return 0;
}

/* The programs only want these of 0 and -0, which they do not change. */
static double of_zero(double x) {
    if (x != 0) {
        abort();
    }
    return x;
}

double sin(double x) { return of_zero(x); }
double tan(double x) { return of_zero(x); }
double atan(double x) { return of_zero(x); }
float sinf(float x) { return (float)of_zero(x); }
float tanf(float x) { return (float)of_zero(x); }
float atanf(float x) { return (float)of_zero(x); }
