/* Prefetching is only a hint. It must not load from its address, but side effects
   of its operands happen. */
#include "runtime.h"

static uint32_t calls;

static VB_NOINLINE void *next(void *address) {
    calls++;
    return address;
}

static VB_NOINLINE uint32_t sum(const uint32_t *values, uint32_t count) {
    uint32_t total = 0;
    for (uint32_t i = 0; i < count; i++) {
        /* Goes past the end of the array. */
        __builtin_prefetch((void *)((uintptr_t)values + 4 * i + 64));
        total += values[i];
    }
    return total;
}

int main(void) {
    static uint32_t values[] = {1, 20, 300, 4000};
    uint32_t count = vb_u32(2);
    volatile uint32_t reads = 7;
    /* No memory is there. */
    void *nowhere = vb_ptr((void *)(uintptr_t)0xfffffff1u);
    __builtin_prefetch(nowhere);
    __builtin_prefetch(nowhere, 1);
    __builtin_prefetch(nowhere, 0, 0);
    __builtin_prefetch(next(nowhere), 1, 3);
    __builtin_prefetch(next(values + count++));
    __builtin_prefetch((void *)(uintptr_t)(reads += 2));
    vb_hex32_nl(sum(vb_ptr(values), 4));
    vb_hex32_nl(calls);
    vb_hex32_nl(count);
    vb_hex32_nl(reads);
    return 0;
}
