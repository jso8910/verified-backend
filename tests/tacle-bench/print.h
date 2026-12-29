/* Runs a program of TACLeBench that does not check its result well enough, and prints
   or checks what it left in its variables. */
#include "../c/runtime.h"

/* The name that the program's `main` gets. */
int program_main(void);
#undef main

/* Prints a hash of an array of integers after each 1000 elements, and at the end. */
#define PRINT_ALL(array, count)                                                    \
    do {                                                                           \
        uint32_t hash = 0;                                                         \
        for (size_t i = 0; i < (count); i++) {                                     \
            vb_hash_u32(&hash, (uint32_t)(array)[i]);                              \
            if (i % 1000 == 999 || i == (count) - 1) {                             \
                vb_hex32_nl(hash);                                                 \
            }                                                                      \
        }                                                                          \
    } while (0)
