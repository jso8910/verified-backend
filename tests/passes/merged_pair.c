/* Two variables of the type T with SIZE bytes together, which GlobalMerge may merge or not. */
#include "runtime.h"

#define REST (SIZE / sizeof(T) - 1)

T first = 1;
T rest[REST] = {2, [REST - 1] = 3};

VB_NOINLINE void change(T by) {
    first += by;
    rest[0] ^= by;
    rest[REST - 1] -= by;
}

int main(void) {
    change((T)vb_u32(0x1234567));
    change((T)vb_u32(0x89abcdf));
    vb_hex32_nl((uint32_t)first);
    vb_hex32_nl((uint32_t)rest[0]);
    vb_hex32_nl((uint32_t)rest[REST - 1]);
    return 0;
}
