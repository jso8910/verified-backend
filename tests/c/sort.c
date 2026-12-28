/* Sorting algorithms: insertion sort, shell sort, and heapsort. */
#include "runtime.h"

static void swap_u32(uint32_t *a, uint32_t *b) {
    uint32_t t = *a;
    *a = *b;
    *b = t;
}

static VB_NOINLINE void insertion_sort_u32(uint32_t *a, size_t n) {
    for (size_t i = 1; i < n; i++) {
        uint32_t key = a[i];
        size_t j = i;
        while (j > 0 && a[j - 1] > key) {
            a[j] = a[j - 1];
            j--;
        }
        a[j] = key;
    }
}

static VB_NOINLINE void shell_sort_u32(uint32_t *a, size_t n) {
    static const size_t gaps[] = {29, 13, 5, 1};
    for (size_t g = 0; g < VB_ARRAY_LEN(gaps); g++) {
        size_t gap = gaps[g];
        for (size_t i = gap; i < n; i++) {
            uint32_t key = a[i];
            size_t j = i;
            while (j >= gap && a[j - gap] > key) {
                a[j] = a[j - gap];
                j -= gap;
            }
            a[j] = key;
        }
    }
}

static void sift_down(uint32_t *a, size_t start, size_t end) {
    size_t root = start;
    for (;;) {
        size_t child = root * 2u + 1u;
        if (child >= end) {
            break;
        }
        if (child + 1u < end && a[child] < a[child + 1u]) {
            child++;
        }
        if (a[root] < a[child]) {
            swap_u32(&a[root], &a[child]);
            root = child;
        } else {
            break;
        }
    }
}

static VB_NOINLINE void heap_sort_u32(uint32_t *a, size_t n) {
    for (size_t i = n / 2u; i > 0u; i--) {
        sift_down(a, i - 1u, n);
    }
    for (size_t end = n; end > 1u; end--) {
        swap_u32(&a[0], &a[end - 1u]);
        sift_down(a, 0u, end - 1u);
    }
}

static VB_NOINLINE void insertion_sort_s32(int32_t *a, size_t n) {
    for (size_t i = 1; i < n; i++) {
        int32_t key = a[i];
        size_t j = i;
        while (j > 0 && a[j - 1] > key) {
            a[j] = a[j - 1];
            j--;
        }
        a[j] = key;
    }
}

static uint32_t check_sorted_u32(const uint32_t *a, size_t n) {
    uint32_t h = (uint32_t)n;
    bool ok = true;
    for (size_t i = 0; i < n; i++) {
        vb_hash_u32(&h, a[i]);
        if (i > 0 && a[i - 1] > a[i]) {
            ok = false;
        }
    }
    return ok ? h : 0xbad00000u;
}

static void run_case_u32(uint32_t *h, const uint32_t *src, size_t n) {
    uint32_t a[64];
    uint32_t b[64];
    uint32_t c[64];

    memcpy(a, src, n * sizeof(uint32_t));
    memcpy(b, src, n * sizeof(uint32_t));
    memcpy(c, src, n * sizeof(uint32_t));

    insertion_sort_u32(a, n);
    shell_sort_u32(b, n);
    heap_sort_u32(c, n);

    uint32_t ha = check_sorted_u32(a, n);
    uint32_t hb = check_sorted_u32(b, n);
    uint32_t hc = check_sorted_u32(c, n);
    vb_hash_u32(h, ha);
    vb_hash_u32(h, (ha == hb && hb == hc) ? 1u : 0u);
}

int main(void) {
    uint32_t src[64];
    uint32_t rng = vb_u32(0xc0ffee01u);
    uint32_t h = 0u;

    for (size_t i = 0; i < 64; i++) {
        src[i] = vb_rng_next(&rng);
    }
    run_case_u32(&h, src, 64);

    for (size_t i = 0; i < 64; i++) {
        src[i] = (uint32_t)(64u - i);
    }
    run_case_u32(&h, src, 64);

    for (size_t i = 0; i < 64; i++) {
        src[i] = (uint32_t)(i & 7u);
    }
    run_case_u32(&h, src, 64);

    for (size_t i = 0; i < 64; i++) {
        src[i] = vb_u32(42u);
    }
    run_case_u32(&h, src, 64);

    int32_t sarr[24];
    for (size_t i = 0; i < 20; i++) {
        uint32_t r = vb_rng_next(&rng);
        sarr[i] = (i & 1u) ? -(int32_t)(r & 0x7ffu) : (int32_t)(r & 0x7ffu);
    }
    sarr[20] = vb_i32(INT32_MAX);
    sarr[21] = vb_i32(INT32_MIN);
    sarr[22] = vb_i32(0);
    sarr[23] = vb_i32(-1);
    insertion_sort_s32(sarr, VB_ARRAY_LEN(sarr));
    for (size_t i = 0; i < VB_ARRAY_LEN(sarr); i++) {
        vb_hash_u32(&h, (uint32_t)sarr[i]);
    }

    vb_hex32_nl(h);
    return 0;
}
