/* Copies of structures with a volatile member. LLVM copies such a structure as
   one vector if all members have the same type. */
#include "runtime.h"

#define VB_PACKED __attribute__((packed))
#define THREE(type) type a; volatile type b; type c;
#define FIVE(type) type a, b; volatile type c; type d, e;

typedef uint8_t *pointer_t;
typedef struct { THREE(uint8_t) } bytes_3;
typedef struct { FIVE(uint8_t) } bytes_5;
typedef struct { THREE(uint16_t) } halves_3;
typedef struct { FIVE(uint16_t) } halves_5;
typedef struct { uint32_t a; volatile uint32_t b; } words_2;
typedef struct { uint32_t a, b; volatile uint32_t c; uint32_t d; } words_4;
typedef struct { THREE(uint32_t) } words_3;
typedef struct { FIVE(uint32_t) } words_5;
typedef struct { FIVE(uint32_t) uint32_t f; } words_6;
typedef struct { FIVE(uint32_t) uint32_t f, g; } words_7;
typedef struct { FIVE(uint32_t) uint32_t f, g, h, i; } words_9;
typedef struct { THREE(uint64_t) } longs_3;
typedef struct { FIVE(float) } floats_5;
typedef struct { THREE(double) } doubles_3;
typedef struct { THREE(pointer_t) } pointers_3;
typedef struct VB_PACKED { FIVE(uint16_t) } packed_halves_5;
typedef struct VB_PACKED { FIVE(uint32_t) } packed_words_5;
typedef struct VB_PACKED { THREE(uint64_t) } packed_longs_3;
typedef struct VB_PACKED { THREE(pointer_t) } packed_pointers_3;
typedef struct { _Alignas(4) uint8_t a; uint8_t b; volatile uint8_t c; uint8_t d; } aligned_bytes_4;

#define ALL(F)                                                                 \
    F(bytes_3) F(bytes_5) F(halves_3) F(halves_5) F(words_2) F(words_4)        \
    F(words_3) F(words_5) F(words_6) F(words_7) F(words_9)                     \
    F(longs_3) F(floats_5) F(doubles_3) F(pointers_3)                          \
    F(packed_halves_5) F(packed_words_5) F(packed_longs_3)                     \
    F(packed_pointers_3) F(aligned_bytes_4)

/* The local variables disappear, and their values become vectors. */
#define FUNCTIONS(type)                                                        \
    static VB_NOINLINE void copy_##type(type *to, const type *from) {          \
        type local = *from;                                                    \
        *to = local;                                                           \
    }                                                                          \
    static VB_NOINLINE void choose_##type(type *to, const type *first,         \
                                          const type *second, int which) {     \
        type local;                                                            \
        if (which)                                                             \
            local = *first;                                                    \
        else                                                                   \
            local = *second;                                                   \
        *to = local;                                                           \
    }                                                                          \
    static VB_NOINLINE void zero_##type(type *to, const type *from,            \
                                        int which) {                           \
        type local = {0};                                                      \
        if (which)                                                             \
            local = *from;                                                     \
        *to = local;                                                           \
    }                                                                          \
    /* Moves each element to the next one. */                                  \
    static VB_NOINLINE void rotate_##type(type *array, int count) {            \
        type carried = array[count - 1];                                       \
        for (int i = 0; i < count; i++) {                                      \
            type next = array[i];                                              \
            array[i] = carried;                                                \
            carried = next;                                                    \
        }                                                                      \
    }                                                                          \
    static VB_NOINLINE type pass_##type(type value, const type *other,         \
                                        int which) {                           \
        type local = value;                                                    \
        if (which)                                                             \
            local = *other;                                                    \
        return local;                                                          \
    }                                                                          \
    static VB_NOINLINE void fill_##type(type *to, const type *from,            \
                                        int byte, int which) {                 \
        type local;                                                            \
        __builtin_memset(&local, byte, sizeof local);                          \
        if (which)                                                             \
            __builtin_memcpy(&local, from, sizeof local / 2);                  \
        *to = local;                                                           \
    }
ALL(FUNCTIONS)

/* What memory around the target of a copy has. */
#define GUARD 0xa5

/* Every byte differs, and is valid for all types here. */
static void fill(uint8_t *bytes, size_t count, uint32_t seed) {
    for (size_t i = 0; i < count; i++)
        bytes[i] = (uint8_t)(seed + 7 * i);
}

/* The target of all copies, and where they put a structure there. */
_Alignas(8) static uint8_t target[80];

/* Counts the bytes that are not as expected, also around the structure. Then
   erases them for the next copy. */
static uint32_t mistakes(const uint8_t *expected, size_t start, size_t count) {
    uint32_t wrong = 0;
    for (size_t i = 0; i < sizeof target; i++)
        wrong += target[i] != (i - start < count ? expected[i - start] : GUARD);
    memset(target, GUARD, sizeof target);
    return wrong;
}

/* The address of a packed structure is odd. */
#define TEST(type)                                                             \
    static uint32_t test_##type(uint32_t seed) {                               \
        _Alignas(8) static uint8_t memory[2][80];                              \
        static type array[3];                                                  \
        const size_t start = _Alignof(type), size = sizeof(type);              \
        type *first = vb_ptr(memory[0] + start);                               \
        type *second = vb_ptr(memory[1] + start);                              \
        type *to = vb_ptr(target + start);                                     \
        uint8_t expected[sizeof(type)];                                        \
        uint32_t wrong = 0;                                                    \
        fill((uint8_t *)first, size, seed);                                    \
        fill((uint8_t *)second, size, seed + 100);                             \
        memset(target, GUARD, sizeof target);                                  \
        for (int which = 0; which < 2; which++) {                              \
            const type *chosen = which ? first : second;                       \
            const uint8_t *bytes = (const uint8_t *)chosen;                    \
            copy_##type(to, chosen);                                           \
            wrong += mistakes(bytes, start, size);                             \
            choose_##type(to, first, second, which);                           \
            wrong += mistakes(bytes, start, size);                             \
            *to = pass_##type(*second, first, which);                          \
            wrong += mistakes(bytes, start, size);                             \
            memset(expected, 0, size);                                         \
            if (which)                                                         \
                memcpy(expected, first, size);                                 \
            zero_##type(to, first, which);                                     \
            wrong += mistakes(expected, start, size);                          \
            memset(expected, 0x5c, size);                                      \
            if (which)                                                         \
                memcpy(expected, first, size / 2);                             \
            fill_##type(to, first, vb_i32(0x5c), which);                       \
            wrong += mistakes(expected, start, size);                          \
        }                                                                      \
        fill((uint8_t *)array, sizeof array, seed);                            \
        rotate_##type(vb_ptr(array), 3);                                       \
        for (size_t i = 0; i < sizeof array; i++) {                            \
            size_t from = (i + 2 * size) % sizeof array;                       \
            wrong += ((uint8_t *)array)[i] != (uint8_t)(seed + 7 * from);      \
        }                                                                      \
        return wrong;                                                          \
    }
ALL(TEST)

#define RUN(type)                                                              \
    vb_puts(#type " ");                                                        \
    vb_hex32_nl(test_##type(vb_u32(1)) + test_##type(vb_u32(0x80)));

int main(void) {
    ALL(RUN)
    return 0;
}
