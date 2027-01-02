/* Addresses in the stack frame that are needed again and again, at places where the stack
   pointer can have moved: inside of calls with arguments on the stack, and after an array of
   variable size. LLVM may calculate such an address again at each of them. */
#include "runtime.h"

/* So many arguments that some are on the stack for each ISA. Each object must be the right
   one, and nothing else may change. */
VB_NOINLINE uint32_t add_all(uint32_t *a, uint32_t *b, uint32_t c, uint32_t d, uint32_t *e,
                             uint32_t f, uint32_t *g, uint32_t *h, uint32_t i, uint32_t *j) {
    *a += c;
    *b += *a ^ d;
    e[1] += *b + f;
    *g += e[1] ^ i;
    *h += *g;
    *j ^= *h;
    return *a + 3 * *b + 5 * e[1] + 7 * *g + 11 * *h + 13 * *j;
}

VB_NOINLINE void fill(uint32_t *words, uint32_t count, uint32_t start) {
    for (uint32_t i = 0; i < count; i++) words[i] = start + i * i;
}

VB_NOINLINE uint32_t sum(const uint32_t *words, uint32_t count) {
    uint32_t result = 0;
    for (uint32_t i = 0; i < count; i++) result = result * 31 + words[i];
    return result;
}

/* A frame whose size is known. An argument of a call comes from another call. */
VB_NOINLINE uint32_t fixed(uint32_t n) {
    uint32_t a = n, b = n + 1, c[3], d = n + 2, e = n + 3, f = n + 4;
    fill(c, 3, n);
    uint32_t r = add_all(&a, &b, n, add_all(&b, &a, 1, n, c, 2, &e, &d, 3, &f), c, n + 5, &d, &e,
                         n + 6, &f);
    for (uint32_t i = 0; i < n; i++)
        r += add_all(&f, &e, i, r, c, n, &a, &b, sum(c, 3), &d);
    return r ^ sum(c, 3) ^ a ^ b << 1 ^ d << 2 ^ e << 3 ^ f << 4;
}

/* The stack pointer moves by another distance each time. */
VB_NOINLINE uint32_t variable(uint32_t n) {
    uint32_t a = n, b = n + 1, c[3], d = n + 2, e = n + 3, r = 0;
    fill(c, 3, n);
    for (uint32_t i = 1; i <= n; i++) {
        uint32_t words[i * 3];
        fill(words, i * 3, r);
        r += add_all(&a, &b, n, add_all(&b, &a, 1, n, c, 2, &e, &d, 3, words), c, i, &d, &e, r,
                     &words[i]);
        r ^= sum(words, i * 3);
    }
    return r ^ sum(c, 3) ^ a ^ b << 1 ^ d << 2 ^ e << 3;
}

/* The same with an offset that is too far for most instructions. */
VB_NOINLINE uint32_t far(uint32_t n) {
    uint32_t a = n, large[3000], b = n + 1, c[3], d = n + 2, e = n + 3;
    fill(large, 3000, n);
    fill(c, 3, n);
    uint32_t words[n + 1];
    fill(words, n + 1, n);
    uint32_t r = add_all(&a, &b, 1, 2, c, 3, &large[2999], &d, 4, &e);
    r ^= add_all(&large[1], words, 5, r, c, 6, &e, &a, 7, &b);
    return r ^ sum(large, 3000) ^ sum(words, n + 1) ^ a ^ b << 1 ^ d << 2 ^ e << 3;
}

int main(void) {
    for (uint32_t n = 0; n < 6; n++) {
        vb_hex32(fixed(vb_u32(n)));
        vb_puts(" ");
        vb_hex32(variable(vb_u32(n)));
        vb_puts(" ");
        vb_hex32(far(vb_u32(n)));
        vb_puts("\n");
    }
    return 0;
}
