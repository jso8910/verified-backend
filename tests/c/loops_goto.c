/* Nested loops (for, while, do-while), break, continue, and forward/backward goto. */
#include "runtime.h"

static VB_NOINLINE uint32_t search_goto(uint32_t target) {
    uint32_t found = 0xffffffffu;
    uint32_t visited = 0u;

    for (uint32_t i = 0; i < 12u; i++) {
        if ((i & 3u) == 2u) {
            continue;
        }
        uint32_t j = 0u;
        while (j < 12u) {
            uint32_t k = 0u;
            do {
                visited++;
                uint32_t v = (i << 8) ^ (j << 4) ^ k;
                if (v == target) {
                    found = visited;
                    goto done;
                }
                if (k == 5u && j == 4u) {
                    break;
                }
                k++;
            } while (k < 10u);
            j++;
        }
    }
done:
    return (found ^ (visited << 16));
}

static VB_NOINLINE uint32_t manual_loop_goto(uint32_t seed, uint32_t steps) {
    uint32_t x = seed;
    uint32_t i = 0u;
    uint32_t acc = 0u;

    if (steps == 0u) {
        goto finish;
    }

loop_head:
    if (i >= steps) {
        goto finish;
    }
    x = vb_rotl32(x, 5) ^ (i + 1u);
    if ((x & 7u) == 3u) {
        acc += x;
        i++;
        goto loop_head;
    }
    acc ^= x + i;
    i++;
    goto loop_head;

finish:
    return acc ^ x;
}

int main(void) {
    uint32_t h = 0xabcdef01u;

    vb_hash_u32(&h, search_goto(vb_u32((7u << 8) ^ (3u << 4) ^ 4u)));
    vb_hash_u32(&h, search_goto(vb_u32((2u << 8) ^ (1u << 4) ^ 1u)));
    vb_hash_u32(&h, search_goto(vb_u32(0xffffu)));

    vb_hash_u32(&h, manual_loop_goto(vb_u32(0x13579bdfu), vb_u32(0u)));
    vb_hash_u32(&h, manual_loop_goto(vb_u32(0x13579bdfu), vb_u32(1u)));
    vb_hash_u32(&h, manual_loop_goto(vb_u32(0x13579bdfu), vb_u32(40u)));

    /* Forward goto jumping past a block with locals. */
    for (uint32_t m = 0; m < 8u; m++) {
        uint32_t mode = vb_u32(m);
        uint32_t out = mode;
        if (mode >= 4u) {
            goto skip;
        }
        {
            uint32_t t = mode * 17u + 3u;
            out = t ^ vb_rotl32(mode, 11);
        }
    skip:
        vb_hash_u32(&h, out);
    }

    vb_hex32_nl(h);
    return 0;
}
