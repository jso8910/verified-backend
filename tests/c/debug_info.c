/* Functions for which -g once stopped the compiler. The tests compile every
   program with and without -g, and the code must be the same. */
#include "runtime.h"

static uint32_t calls;

static VB_NOINLINE void count(void) {
    calls++;
}

/* The epilogue is in the middle, and describes x at the end of its block. */
static VB_NOINLINE void call_if(int x) {
    if (x)
        count();
}

/* A variable in two registers. */
static VB_NOINLINE int64_t three_times(int a) {
    int64_t x = a;
    x *= 3;
    return x;
}

/* A label, and variables that move, are constant or disappear. */
static VB_NOINLINE uint32_t sum(const uint32_t *values, int n) {
    uint32_t total = 0, unused = 5, last = 0;
    int i = 0;
again:
    if (i < n) {
        uint32_t copy[n];
        copy[i] = values[i];
        last = copy[i];
        total += last ^ unused;
        i++;
        goto again;
    }
    return total + last;
}

/* Moving the stack pointer needs free registers if the frame is large. */
static VB_NOINLINE void fill(char *at) {
    *at = (char)calls++;
}

static VB_NOINLINE int large_frame(int n) {
    char big[100000];
    int k = n * 3;
    big[5] = 1;
    fill(big);
    int j = k + big[5];
    fill(big + j);
    return j + big[0] * 16 + big[j] * 256;
}

int main(void) {
    static uint32_t values[] = {1, 20, 300, 4000};
    call_if(vb_i32(0));
    call_if(vb_i32(1));
    vb_hex32_nl(calls);
    int64_t product = three_times(vb_i32(-1000000000));
    vb_hex32_nl((uint32_t)product);
    vb_hex32_nl((uint32_t)(product >> 32));
    vb_hex32_nl(sum(vb_ptr(values), 4));
    vb_hex32_nl((uint32_t)large_frame(vb_i32(30)));
    return 0;
}
