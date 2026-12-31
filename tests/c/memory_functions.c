/* memcpy, memmove and memset with every alignment, short and long, and overlapping.
   Each result is compared with one that is calculated byte by byte, and so are the
   bytes around it, which must not change. The test memory_functions also runs this
   program with wrong versions of the functions, which it must find. */
#include "runtime.h"

#ifdef VB_HOST
#include <stdlib.h>
#endif

#define SIZE 72
/* The first address of a test, which is aligned. */
#define START 12
#define LONGEST 41

/* The union aligns the bytes, and makes it fast to fill them. */
typedef union {
    uint8_t bytes[SIZE];
    uint32_t words[SIZE / 4];
} buffer;

static buffer original, source, target;
static uint32_t hash = 1;

static void restore(buffer *b) {
    for (size_t i = 0; i < SIZE / 4; i++) {
        b->words[i] = original.words[i];
    }
}

static void fail(const char *function, size_t to, size_t from, size_t n) {
    vb_puts(function);
    vb_puts(" is wrong: ");
    vb_hex32_nl((uint32_t)(to << 16 | from << 8 | n));
#ifdef VB_HOST
    exit(1);
#else
    vb_finish(1);
#endif
}

/* Checks that `b` has n new bytes from `to` on, and the original ones around them.
   The new ones are the original ones from `from` on, or `fill` if it is no byte. */
static void check(const char *function, const buffer *b, size_t to, size_t from,
                  size_t n, int fill) {
    for (size_t i = 0; i < SIZE; i++) {
        uint8_t expected = original.bytes[i];
        if (i >= to && i < to + n) {
            expected = fill >= 0 ? (uint8_t)fill : original.bytes[from + (i - to)];
        }
        if (b->bytes[i] != expected) {
            fail(function, to, from, n);
        }
    }
    vb_hash_u32(&hash, b->bytes[to] + (uint32_t)n);
}

int main(void) {
    uint32_t state = vb_u32(2463534242u);
    for (size_t i = 0; i < SIZE; i++) {
        original.bytes[i] = (uint8_t)(vb_rng_next(&state) >> 11);
    }
    restore(&source);

    for (size_t to = START; to < START + 4; to++) {
        for (size_t n = 0; n <= LONGEST; n++) {
            uint8_t *dst = vb_ptr(target.bytes + to);
            for (size_t from = START; from < START + 4; from++) {
                restore(&target);
                if (memcpy(dst, vb_ptr(source.bytes + from), vb_u32((uint32_t)n)) != dst) {
                    fail("the result of memcpy", to, from, n);
                }
                check("memcpy", &target, to, from, n, -1);
            }
            /* Only the lowest byte of the number counts. */
            int value = vb_i32(n % 2 ? 0x1a5 : -0x7f);
            restore(&target);
            if (memset(dst, value, vb_u32((uint32_t)n)) != dst) {
                fail("the result of memset", to, 0, n);
            }
            check("memset", &target, to, 0, n, value & 0xff);
        }
    }
    check("memcpy changed the source, and", &source, 0, 0, 0, -1);

    /* Both directions, less than one word apart, one word, and more. */
    static const int8_t distances[] = {-8, -5, -4, -3, -2, -1, 0, 1, 2, 3, 4, 5, 8};
    for (size_t from = START; from < START + 4; from++) {
        for (size_t i = 0; i < VB_ARRAY_LEN(distances); i++) {
            size_t to = from + (size_t)(ptrdiff_t)distances[i];
            uint8_t *dst = vb_ptr(target.bytes + to);
            for (size_t n = 0; n <= LONGEST; n++) {
                restore(&target);
                if (memmove(dst, vb_ptr(target.bytes + from), vb_u32((uint32_t)n)) != dst) {
                    fail("the result of memmove", to, from, n);
                }
                check("memmove", &target, to, from, n, -1);
            }
        }
    }
    vb_hex32_nl(hash);
    return 0;
}
