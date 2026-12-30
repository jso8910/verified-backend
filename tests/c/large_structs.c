/* Passing structures just below, at and above 64 bytes, and larger ones. They
 * start in each argument register and on the stack, and the callee changes its
 * copy. */
#include "runtime.h"
#include <stdarg.h>

#define FOR_EACH_TYPE(X) \
    X(56, 1) X(60, 4) X(63, 1) X(64, 1) X(64, 4) X(64, 8) X(65, 1) X(66, 2) \
    X(67, 1) X(68, 4) X(72, 8) X(80, 4) X(80, 8) X(127, 1) X(128, 8) X(200, 8) \
    X(1001, 1) X(4096, 8)

/* Changes all bytes, and returns a hash of what was there. The compiler cannot
 * know which bytes these are. */
static VB_NOINLINE uint32_t change(uint8_t *bytes, size_t size) {
    uint32_t h = (uint32_t)size;
    for (size_t i = 0; i < size; i++) {
        vb_hash_u32(&h, bytes[i]);
        bytes[i] = (uint8_t)~bytes[i];
    }
    return h;
}

static VB_NOINLINE void fill(uint8_t *bytes, size_t size, uint32_t seed) {
    for (size_t i = 0; i < size; i++) {
        bytes[i] = (uint8_t)vb_rng_next(&seed);
    }
}

#define BYTES(s) ((uint8_t *)&(s))
#define TYPE(N, A) s_##N##_##A##_t

#define DEF_TYPE(N, A) \
    typedef struct { _Alignas(A) uint8_t b[N]; } TYPE(N, A); \
    /* The number is that of the words before the structure. */ \
    static VB_NOINLINE uint32_t at0_##N##_##A(TYPE(N, A) s, uint32_t z) { \
        return change(BYTES(s), N) ^ z; \
    } \
    static VB_NOINLINE uint32_t at1_##N##_##A(uint32_t a, TYPE(N, A) s, uint32_t z) { \
        return change(BYTES(s), N) ^ a * 3u ^ z; \
    } \
    static VB_NOINLINE uint32_t at2_##N##_##A(uint32_t a, uint32_t b, TYPE(N, A) s, \
                                              uint64_t z) { \
        return change(BYTES(s), N) ^ a * 3u ^ b * 5u ^ (uint32_t)(z >> 7); \
    } \
    static VB_NOINLINE uint32_t at3_##N##_##A(uint32_t a, uint32_t b, uint32_t c, \
                                              TYPE(N, A) s, uint32_t z) { \
        return change(BYTES(s), N) ^ a * 3u ^ b * 5u ^ c * 7u ^ z; \
    } \
    static VB_NOINLINE uint32_t at9_##N##_##A(uint64_t a, uint64_t b, uint64_t c, uint64_t d, \
                                              uint32_t e, TYPE(N, A) s, uint32_t z) { \
        return change(BYTES(s), N) ^ (uint32_t)(a ^ b * 3u ^ c * 5u ^ d * 7u) ^ e ^ z; \
    } \
    /* Two copies, of which only one may change at a time. */ \
    static VB_NOINLINE uint32_t two_##N##_##A(TYPE(N, A) s, TYPE(N, A) t) { \
        uint32_t h = change(BYTES(s), N); \
        h = h * 31u + change(BYTES(t), N); \
        h = h * 31u + change(BYTES(s), N); \
        return h * 31u + change(BYTES(t), N); \
    } \
    static VB_NOINLINE uint32_t variadic_##N##_##A(uint32_t count, ...) { \
        va_list list; \
        va_start(list, count); \
        uint32_t h = count; \
        for (uint32_t i = 0; i < count; i++) { \
            TYPE(N, A) s = va_arg(list, TYPE(N, A)); \
            h = h * 31u + change(BYTES(s), N); \
            h = h * 31u + va_arg(list, uint32_t); \
        } \
        va_end(list); \
        return h; \
    } \
    /* A structure before the variadic arguments. */ \
    static VB_NOINLINE uint32_t named_##N##_##A(TYPE(N, A) s, uint32_t count, ...) { \
        va_list list; \
        va_start(list, count); \
        uint32_t h = change(BYTES(s), N); \
        for (uint32_t i = 0; i < count; i++) { \
            h = h * 31u + va_arg(list, uint32_t); \
        } \
        va_end(list); \
        return h; \
    } \
    /* Passes its own copy on. All of its argument registers are in use, and \
     * the next call needs the same ones. */ \
    static VB_NOINLINE uint32_t forward_##N##_##A(uint32_t a, uint32_t b, TYPE(N, A) s, \
                                                  uint32_t z) { \
        uint32_t h = at3_##N##_##A(b, a, z, s, 5u); \
        BYTES(s)[(N) - 1] ^= 0x55u; \
        h = h * 31u + at0_##N##_##A(s, a); \
        h = h * 31u + at2_##N##_##A(z, b, s, a); \
        return h * 31u + (change(BYTES(s), N) ^ a * 3u ^ b * 5u ^ z); \
    } \
    /* Moves the stack pointer before the call. */ \
    static VB_NOINLINE uint32_t dynamic_##N##_##A(uint32_t size, const TYPE(N, A) *s) { \
        uint8_t bytes[size]; \
        fill(bytes, size, size); \
        uint32_t h = at1_##N##_##A(size, *s, 6u); \
        return h ^ change(bytes, size); \
    } \
    static VB_NOINLINE uint32_t run_##N##_##A(uint32_t seed) { \
        static TYPE(N, A) global; \
        TYPE(N, A) s; \
        fill(BYTES(s), N, seed); \
        fill(BYTES(global), N, seed + 1u); \
        uint32_t h = at0_##N##_##A(s, 1u); \
        h = h * 31u + at1_##N##_##A(1u, global, 2u); \
        h = h * 31u + at2_##N##_##A(1u, 2u, s, 0x123456789abull); \
        h = h * 31u + at3_##N##_##A(1u, 2u, 3u, global, 4u); \
        h = h * 31u + at9_##N##_##A(1u, 2u, 3u, 4u, 5u, s, 6u); \
        h = h * 31u + two_##N##_##A(s, s); \
        h = h * 31u + variadic_##N##_##A(2u, s, 7u, global, 8u); \
        h = h * 31u + named_##N##_##A(s, 3u, 9u, 10u, 11u); \
        h = h * 31u + dynamic_##N##_##A(37u, &s); \
        h = h * 31u + forward_##N##_##A(12u, 13u, s, 14u); \
        /* No call may have changed them. */ \
        h = h * 31u + change(BYTES(s), N); \
        return h * 31u + change(BYTES(global), N); \
    }

FOR_EACH_TYPE(DEF_TYPE)

int main(void) {
    uint32_t seed = vb_u32(0x24681357u);

#define CALL_TYPE(N, A) vb_hex32_nl(run_##N##_##A(seed + (N) * 7u + (A)));
    FOR_EACH_TYPE(CALL_TYPE)
    return 0;
}
