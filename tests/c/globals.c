/* Global, static, and const data, including pointers in static initializers. */
#include "runtime.h"

typedef struct node {
    uint32_t val;
    const char *label;
    const struct node *next;
} node_t;

int32_t g_init_i32 = -42;
uint64_t g_init_u64 = 0x0123456789abcdefull;
int32_t g_bss_i32;
uint32_t g_bss_arr[8];

static uint32_t s_counter = 100u;
static const uint32_t s_table[6] = {3u, 1u, 4u, 1u, 5u, 9u};

static const node_t s_nodes[4] = {
    {11u, "alpha", &s_nodes[2]},
    {22u, "beta",  NULL},
    {33u, "gamma", &s_nodes[3]},
    {44u, "delta", &s_nodes[1]},
};

static const node_t *g_head = &s_nodes[0];

static const int32_t *const s_ptrs[3] = {&g_init_i32, &g_bss_i32, NULL};

static VB_NOINLINE uint32_t next_id(uint32_t step) {
    static uint32_t local_state = 7u;
    static uint32_t local_bss;
    local_state ^= step;
    local_state += 13u;
    local_bss += local_state;
    return local_bss;
}

static VB_NOINLINE uint32_t hash_str(const char *s) {
    uint32_t h = 0x811c9dc5u;
    while (*s != '\0') {
        vb_hash_u32(&h, (uint8_t)*s++);
    }
    return h;
}

int main(void) {
    uint32_t h = 0u;

    /* Verify .bss globals start at zero. */
    vb_hash_u32(&h, (uint32_t)g_bss_i32);
    for (size_t i = 0; i < VB_ARRAY_LEN(g_bss_arr); i++) {
        vb_hash_u32(&h, g_bss_arr[i]);
        g_bss_arr[i] = (uint32_t)(i + 1u) * vb_u32(7u);
    }
    for (size_t i = 0; i < VB_ARRAY_LEN(g_bss_arr); i++) {
        vb_hash_u32(&h, g_bss_arr[i]);
    }

    vb_hash_u32(&h, (uint32_t)g_init_i32);
    vb_hash_u64(&h, g_init_u64);
    g_init_i32 += (int32_t)vb_u32(100u);
    g_bss_i32 = (int32_t)vb_u32(77u);
    s_counter += vb_u32(25u);
    vb_hash_u32(&h, s_counter);

    for (size_t i = 0; i < VB_ARRAY_LEN(s_table); i++) {
        vb_hash_u32(&h, s_table[i]);
    }

    for (size_t i = 0; i < VB_ARRAY_LEN(s_ptrs); i++) {
        if (s_ptrs[i] != NULL) {
            vb_hash_u32(&h, (uint32_t)*s_ptrs[i]);
        } else {
            vb_hash_u32(&h, 0xffffffffu);
        }
    }

    const node_t *cur = (const node_t *)vb_ptr((void *)g_head);
    while (cur != NULL) {
        vb_hash_u32(&h, cur->val);
        vb_hash_u32(&h, hash_str(cur->label));
        vb_hash_u32(&h, (cur == &s_nodes[2]) ? 1u : 0u);
        cur = cur->next;
    }

    for (uint32_t i = 0; i < 6u; i++) {
        vb_hash_u32(&h, next_id(vb_u32(i * 3u + 1u)));
    }

    vb_hex32_nl(h);
    return 0;
}
