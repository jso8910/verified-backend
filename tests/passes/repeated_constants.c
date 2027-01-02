/* Constants and addresses in the stack frame that are needed at many places at once. */
#include "runtime.h"

static void *volatile place;
#define BARRIER() (place = 0)
#define USE(x) (place = (x))
#define SAME(x) ((x) = vb_ptr(x))

extern uint32_t missing __attribute__((weak));
static volatile uint32_t sink;
uint32_t table[300];

VB_NOINLINE uint32_t mix(uint32_t a, uint32_t b) { return (a << 3 | a >> 29) ^ b; }

VB_NOINLINE uint32_t pressure(uint32_t n) {
    uint32_t h = n;
    for (uint32_t i = 0; i < n; i++) {
        h = mix(h, 0x12345679u) + (h & 0x00ff00ffu) + (h ^ 0x89abcdefu);
        h = mix(h, 5) + (h | 0x10000u) - (h & 0xfffffff0u);
        h ^= i * 0x1000193u;
        h = mix(mix(h, 0x12345679u), 0x89abcdefu) + 0x00ff00ffu;
        h += (h > 0x7fffffffu) ? 0xffffu : 0xffff0000u;
        h = mix(h, 77) + mix(77, h) + mix(5, 77);
    }
    return h;
}

/* A comparison whose flags are still needed while constants are calculated. */
VB_NOINLINE uint32_t between_flags(uint32_t a, uint32_t b, uint32_t c) {
    uint32_t r = a < b ? 5 : 77;
    r += a < b ? 0x12345679u : 9;
    r ^= (int32_t)a > (int32_t)c ? 0x10000u : 0;
    uint64_t wide = ((uint64_t)a << 32 | b) + 0x0000000500000001ull;
    wide -= (uint64_t)b << 32 | c;
    r += wide > 0x1234567900000005ull ? 1 : 2;
    return r ^ (uint32_t)wide ^ (uint32_t)(wide >> 32);
}

VB_NOINLINE uint32_t objects(uint32_t n) {
    uint32_t a = n, b[4] = {1, 2, 3, n}, c = 7;
    uint32_t *p = &b[2], *q = &a;
    for (uint32_t i = 0; i <= n; i++) {
        USE(&a); USE(&b[2]); USE(&c);
        SAME(p); SAME(q);
        *p += mix(*q, i);
        *q ^= mix(b[3], *p);
        sink = (uint32_t)(&b[2] == p) + (uint32_t)(q == &a);
        c += sink + (&missing == 0);
        memcpy(&table[i], b, sizeof b);
        memset(&b[i & 1], (int)i + 1, 4);
    }
    return a ^ b[0] ^ b[1] << 1 ^ b[2] << 2 ^ b[3] << 3 ^ c << 4 ^ table[n];
}

struct small { unsigned _BitInt(24) x; bool y; };
VB_NOINLINE uint32_t odd_sizes(uint32_t n, volatile bool *more) {
    volatile unsigned _BitInt(24) a = 0;
    volatile bool b = false;
    volatile uint8_t c = 0;
    volatile uint16_t d = 0;
    volatile uint64_t e = 0;
    volatile float f = 0;
    volatile double g = 0;
    uint32_t i = 0;
    do {
        a = 0xabcdefwb; b = true; c = 0x80; d = 0x8000; e = 0xffffffff80000000ull;
        f = 1.1f; g = 1.1;
        i += (uint32_t)a + b + c + d + (uint32_t)(e >> 31);
        a = 0x800000uwb;
        i += (uint32_t)a;
    } while (*more && i < n);
    return i ^ vb_f32_bits(f) ^ (uint32_t)vb_f64_bits(g);
}

/* The value of a phi comes from a constant on each way. */
VB_NOINLINE uint32_t ways(uint32_t n) {
    uint32_t x, h = 0;
    for (uint32_t i = 0; i < n; i++) {
        switch (i % 5) {
        case 0: x = 0x12345679u; break;
        case 1: x = 5; break;
        case 2: x = 0x89abcdefu; BARRIER(); break;
        case 3: x = (uint32_t)(table - table) + 65536; break;
        default: x = mix(h, 5); break;
        }
        h = mix(h, x) + x;
    }
    return h;
}

/* The stack pointer moves between the uses of an address. */
VB_NOINLINE uint32_t moving(uint32_t n) {
    uint32_t a[2] = {n, 3}, h = 0;
    for (uint32_t i = 1; i < n; i++) {
        uint32_t *v = __builtin_alloca(4 * i);
        v[i - 1] = 0; v[0] = i; v[i - 1] += a[0];
        USE(a); USE(v);
        a[1] += mix(v[i - 1], v[0]);
        h ^= mix(a[1], (uint32_t)(&a[1] - a));
    }
    return h ^ a[0] ^ a[1];
}

int main(void) {
    volatile bool more = true;
    for (uint32_t n = 0; n < 8; n++) {
        vb_hex32_nl(pressure(vb_u32(n)));
        vb_hex32_nl(between_flags(vb_u32(n), vb_u32(3), vb_u32(0u - n)));
        vb_hex32_nl(between_flags(vb_u32(0x80000000u + n), vb_u32(0u - n), vb_u32(5)));
        vb_hex32_nl(objects(vb_u32(n)));
        vb_hex32_nl(ways(vb_u32(n * 3)));
        vb_hex32_nl(moving(vb_u32(n)));
        vb_hex32_nl(odd_sizes(vb_u32(n << 28), &more));
    }
    return 0;
}
