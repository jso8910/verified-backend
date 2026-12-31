/* The functions that Clang also calls by itself, for example to copy a structure. */
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

/* Clang must never turn a loop below into a call of the same function. Clang 23 does
   not do it here without the attribute either, but nothing else promises it. */
#ifdef __clang__
#define VB_NO_BUILTIN __attribute__((no_builtin))
#else
#define VB_NO_BUILTIN
#endif

/* Copies and fills go word by word if all addresses are aligned, as in common C
   libraries, and otherwise byte by byte.

   C allows an access to an object only through its own type or a character type.
   may_alias makes this type an exception, like a character type, so that Clang cannot
   assume that a word and an object of another type are different memory. */
typedef uint32_t __attribute__((may_alias)) word;

static inline bool is_aligned(const void *p) {
    return (uintptr_t)p % sizeof(word) == 0;
}

/* From the first byte to the last, so dst may overlap a src that is behind it. */
VB_NO_BUILTIN
static inline void copy_forward(uint8_t *dst, const uint8_t *src, size_t n) {
    size_t i = 0;
    if (is_aligned(dst) && is_aligned(src)) {
        for (; n - i >= sizeof(word); i += sizeof(word)) {
            *(word *)(dst + i) = *(const word *)(src + i);
        }
    }
    for (; i < n; i++) {
        dst[i] = src[i];
    }
}

VB_NO_BUILTIN
void *memcpy(void *dst, const void *src, size_t n) {
    copy_forward(dst, src, n);
    return dst;
}

VB_NO_BUILTIN
void *memmove(void *dst, const void *src, size_t n) {
    uint8_t *d = dst;
    const uint8_t *s = src;
    if ((uintptr_t)d < (uintptr_t)s) {
        copy_forward(d, s, n);
    } else if ((uintptr_t)d > (uintptr_t)s) {
        /* From the last byte to the first. The bytes after the last whole word go
           first, and then the rest is a number of words. */
        size_t bytes = is_aligned(d) && is_aligned(s) ? n % sizeof(word) : n;
        for (; bytes > 0; bytes--) {
            n--;
            d[n] = s[n];
        }
        for (; n > 0; n -= sizeof(word)) {
            *(word *)(d + n - sizeof(word)) = *(const word *)(s + n - sizeof(word));
        }
    }
    return dst;
}

VB_NO_BUILTIN
void *memset(void *dst, int c, size_t n) {
    uint8_t *d = dst;
    uint8_t byte = (uint8_t)c;
    size_t i = 0;
    if (is_aligned(d)) {
        /* No multiplication, which some ISAs do not have. */
        word pair = (word)byte << 8 | byte;
        word all = pair << 16 | pair;
        for (; n - i >= sizeof(word); i += sizeof(word)) {
            *(word *)(d + i) = all;
        }
    }
    for (; i < n; i++) {
        d[i] = byte;
    }
    return dst;
}

VB_NO_BUILTIN
int memcmp(const void *a, const void *b, size_t n) {
    const uint8_t *pa = (const uint8_t *)a;
    const uint8_t *pb = (const uint8_t *)b;
    for (size_t i = 0; i < n; i++) {
        if (pa[i] != pb[i]) {
            return (int)pa[i] - (int)pb[i];
        }
    }
    return 0;
}
