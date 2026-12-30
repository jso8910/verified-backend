#include "print.h"

struct sha {
    unsigned long digest[5], count[2], data[16];
};

void sha_transform(struct sha *info);

/* The program itself checks only the length of its data. Its digest is not a right one,
   and depends on the alignment of an array, because the function that copies memory
   leaves out most words. So this checks the main calculation, with the text "abc" from
   the standard of 1993 that defines SHA-0. */
static const uint32_t expected[5] = {0x0164b8a9, 0x14cd2a5e, 0x74c4f7ff, 0x082c4d97,
                                     0xf1edf880};

int main(void) {
    int status = program_main();
/* This machine's `long` has more than the 32 bits that the program needs. */
#ifndef VB_HOST
    struct sha info = {
        .digest = {0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0},
        .data = {0x61626380, [15] = 24},
    };
    sha_transform(&info);
    for (int i = 0; i < 5; i++) {
        if (info.digest[i] != expected[i]) {
            return 1;
        }
    }
#endif
    return status;
}
