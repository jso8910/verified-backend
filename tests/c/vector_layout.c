/* Clang and LLVM must place vectors in structures and arrays in the same way.
   Clang calculates the offsets here, and LLVM places the bytes of the variables.
   Vectors are an extension of GCC, but LLVM also uses them for plain C. */
#include "runtime.h"

#define VECTOR(name, element, count)                                           \
    typedef element name __attribute__((vector_size(count * sizeof(element)))); \
    typedef struct {                                                           \
        uint8_t before;                                                        \
        name one;                                                              \
        uint8_t between;                                                       \
        name many[2];                                                          \
        uint16_t after;                                                        \
    } in_##name;                                                               \
    ALIGNED(name, element)                                                     \
    /* Not static, so that LLVM reads them from memory. */                     \
    in_##name variable_##name[2] = {                                           \
        {1, {2, 3}, 4, {{5, 6}, {7, 8}}, 9},                                   \
        {11, {12, 13}, 14, {{15, 16}, {17, 18}}, 19},                          \
    };                                                                         \
    static VB_NOINLINE const element *second_##name(const in_##name *all,      \
                                                    uint32_t i) {              \
        return (const element *)&all[i].many[1];                               \
    }                                                                          \
    static uint32_t test_##name(void) {                                        \
        uint32_t wrong = 0;                                                    \
        for (uint32_t i = 0; i < 2; i++) {                                     \
            const uint8_t *start = (const uint8_t *)vb_ptr(variable_##name);   \
            start += i * sizeof(in_##name);                                    \
            uint32_t base = 10 * i;                                            \
            element found[2];                                                  \
            uint16_t after;                                                    \
            wrong += start[0] != base + 1;                                     \
            memcpy(found, start + offsetof(in_##name, one), sizeof found);     \
            wrong += found[0] != base + 2 || found[1] != base + 3;             \
            wrong += start[offsetof(in_##name, between)] != base + 4;          \
            memcpy(found, start + offsetof(in_##name, many), sizeof found);    \
            wrong += found[0] != base + 5 || found[1] != base + 6;             \
            size_t second = offsetof(in_##name, many) + sizeof(name);          \
            memcpy(found, start + second, sizeof found);                       \
            wrong += found[0] != base + 7 || found[1] != base + 8;             \
            wrong += (const uint8_t *)second_##name(variable_##name, i) !=     \
                     start + second;                                           \
            memcpy(&after, start + offsetof(in_##name, after), sizeof after);  \
            wrong += after != base + 9;                                        \
        }                                                                      \
        return wrong;                                                          \
    }

/* On our targets, vectors are aligned to the size of an element. */
#ifdef VB_HOST
#define ALIGNED(name, element)
#else
#define ALIGNED(name, element)                                                 \
    _Static_assert(_Alignof(name) == sizeof(element), "alignment");            \
    _Static_assert(offsetof(in_##name, one) == sizeof(element), "offset");
#endif

#define ALL(F)                                                                 \
    F(bytes_2, uint8_t, 2) F(bytes_4, uint8_t, 4) F(bytes_16, uint8_t, 16)     \
    F(halves_2, uint16_t, 2) F(halves_8, uint16_t, 8)                          \
    F(words_2, uint32_t, 2) F(words_4, uint32_t, 4) F(words_8, uint32_t, 8)    \
    F(longs_2, uint64_t, 2) F(longs_4, uint64_t, 4)                            \
    F(floats_4, float, 4) F(doubles_2, double, 2)
ALL(VECTOR)

int main(void) {
#define RUN(name, element, count)                                              \
    vb_puts(#name " ");                                                        \
    vb_hex32_nl(test_##name());
    ALL(RUN)
    return 0;
}
