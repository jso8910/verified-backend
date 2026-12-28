/* Function pointers, dispatch tables, callbacks, and vtable-style structs. */
#include "runtime.h"

typedef struct {
    uint32_t lo;
    uint32_t hi;
} pair_t;

typedef uint32_t (*bin_fn)(uint32_t, uint32_t);
typedef pair_t (*pair_fn)(pair_t, uint32_t);

typedef struct {
    uint32_t id;
    bin_fn apply;
    pair_fn step;
} vtable_t;

static VB_NOINLINE uint32_t op_add(uint32_t a, uint32_t b) { return a + b; }
static VB_NOINLINE uint32_t op_sub(uint32_t a, uint32_t b) { return a - b; }
static VB_NOINLINE uint32_t op_xor(uint32_t a, uint32_t b) { return a ^ b; }
static VB_NOINLINE uint32_t op_rot(uint32_t a, uint32_t b) { return vb_rotl32(a, b) ^ b; }

static VB_NOINLINE pair_t pstep_a(pair_t p, uint32_t k) {
    pair_t r = {p.lo + k, p.hi ^ vb_rotl32(k, 5)};
    return r;
}

static VB_NOINLINE pair_t pstep_b(pair_t p, uint32_t k) {
    pair_t r = {p.hi ^ k, p.lo - k};
    return r;
}

static const bin_fn s_ops[4] = {op_add, op_sub, op_xor, op_rot};

static const vtable_t s_vtables[2] = {
    {1u, op_add, pstep_a},
    {2u, op_rot, pstep_b},
};

static VB_NOINLINE bin_fn choose_op(uint32_t idx) {
    if (idx >= VB_ARRAY_LEN(s_ops)) {
        return NULL;
    }
    return s_ops[idx];
}

static VB_NOINLINE uint32_t fold_with(uint32_t acc, const uint32_t *vals, size_t n, bin_fn fn) {
    for (size_t i = 0; i < n; i++) {
        acc = fn(acc, vals[i]);
    }
    return acc;
}

int main(void) {
    uint32_t vals[8];
    uint32_t rng = vb_u32(0x33445566u);
    for (size_t i = 0; i < VB_ARRAY_LEN(vals); i++) {
        vals[i] = vb_rng_next(&rng);
    }

    uint32_t h = 0x10101010u;
    for (uint32_t i = 0; i < 6u; i++) {
        bin_fn fn = choose_op(vb_u32(i));
        if (fn != NULL) {
            vb_hash_u32(&h, fold_with(i + 1u, vals, VB_ARRAY_LEN(vals), fn));
        } else {
            vb_hash_u32(&h, 0xffffffffu);
        }
    }

    pair_t p = {vb_u32(0x12345678u), vb_u32(0x9abcdef0u)};
    for (uint32_t i = 0; i < 8u; i++) {
        const vtable_t *vt = &s_vtables[vb_u32(i) & 1u];
        uint32_t v = vt->apply(p.lo, vals[i]);
        p = vt->step(p, v ^ vt->id);
        vb_hash_u32(&h, p.lo);
        vb_hash_u32(&h, p.hi);
    }

    vb_hex32_nl(h);
    return 0;
}
