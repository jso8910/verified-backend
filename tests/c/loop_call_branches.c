/* Loops with branches in every position around non-inlined function calls. */
#include "runtime.h"

static VB_NOINLINE uint32_t step_a(uint32_t x, uint32_t y) {
    return vb_rotl32(x ^ 0x9e3779b9u, y & 15u) + y;
}

static VB_NOINLINE uint32_t step_b(uint32_t x) {
    if (x == 0u) {
        return 0u;
    }
    return (x >> 1) ^ ((x & 1u) ? 0x1357u : 0u);
}

static VB_NOINLINE uint32_t step_c(uint32_t a, uint32_t b, uint32_t c) {
    return (a + b) ^ vb_rotr32(c, a & 7u);
}

int main(void) {
    uint32_t h = 0x5a5aa5a5u;
    uint32_t x = vb_u32(0x12345678u);
    uint32_t n = vb_u32(32u);

    /* 1. Call as first statement of body (header branch jumps right into call). */
    for (uint32_t i = 0u; i < n; i++) {
        x = step_a(x, i);
        h ^= x;
    }
    vb_hex32_nl(h);

    /* 2. Call as last statement of body (back-edge branch right after call). */
    for (uint32_t i = 0u; i < n; i++) {
        uint32_t t = (x ^ i) + 3u;
        if ((t & 3u) == 0u) {
            h += t;
        }
        x = step_a(t, i + 1u);
    }
    vb_hash_u32(&h, x);
    vb_hex32_nl(h);

    /* 3. Branch immediately before call, skipping call, and if/else calling both sides. */
    for (uint32_t i = 0u; i < n; i++) {
        uint32_t pre = x ^ i;
        if ((i & 3u) == 0u) {
            x = step_a(x, i);
        }
        if ((i & 1u) != 0u) {
            x = step_b(step_a(x, pre));
        } else {
            x = step_c(x, pre, i);
        }
        /* Branch immediately after call on return value. */
        if ((x & 0x80u) != 0u) {
            h = vb_rotl32(h, 3) ^ x;
        } else {
            h += pre;
        }
    }
    vb_hex32_nl(h);

    /* 4. Two calls separated by a conditional branch keeping first result and loop var live. */
    for (uint32_t i = 0u; i < n; i++) {
        uint32_t r1 = step_a(x, i);
        uint32_t keep = i * 5u + 1u;
        uint32_t mid = ((r1 ^ keep) & 1u) ? (r1 + 7u) : (keep ^ 0xaa55u);
        uint32_t r2 = step_c(r1, mid, keep);
        /* Branch immediately after call on a pre-call variable. */
        if ((keep & 2u) != 0u) {
            h ^= r2;
        } else {
            h += r1;
        }
        x = r2;
    }
    vb_hex32_nl(h);

    /* 5. Continue and break before and after calls. */
    for (uint32_t i = 0u; i < n; i++) {
        if (i == 5u) {
            continue;
        }
        if (i == 27u) {
            break;
        }
        uint32_t r = step_a(x, i);
        if ((r & 7u) == 3u) {
            continue;
        }
        if ((r & 0xffu) == 0x42u) {
            break;
        }
        x = step_b(r) ^ i;
        vb_hash_u32(&h, x);
    }
    vb_hex32_nl(h);

    /* 6. Call inside the loop condition. */
    uint32_t c = vb_u32(0x1ffu);
    uint32_t steps = 0u;
    while ((c = step_b(c)) != 0u && steps < 40u) {
        vb_hash_u32(&h, c);
        steps++;
    }
    vb_hash_u32(&h, steps);
    vb_hex32_nl(h);

    return 0;
}
