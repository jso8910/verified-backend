/* Runs a program of TACLeBench that does not check its result, and prints what
   it left in its variables. */
#include "../c/runtime.h"

/* The name that the program's `main` gets. */
int program_main(void);
#undef main

static void print_bytes(const void *data, size_t count) {
    const uint8_t *bytes = data;
    uint32_t hash = 0;
    for (size_t i = 0; i < count; i++) {
        vb_hash_u32(&hash, bytes[i]);
        if (i % 1000 == 999 || i == count - 1) {
            vb_hex32_nl(hash);
        }
    }
}
