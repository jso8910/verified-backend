#include "print.h"

struct random {
    unsigned int bytes_needed;
    uint8_t state[16];
    unsigned int output_available;
    uint8_t output[16];
};

void md5_InitRandomStruct(struct random *random);

/* The program itself only counts bytes. All that it calculates is in local variables, so
   this calls its main function again. That one adds the MD5 of a single zero byte 256
   times to a number of 128 bits, which moves the MD5, 93b885ad fe0da089 cdf63490
   4fd59f71, by one byte. */
static const uint8_t expected[16] = {0xb8, 0x85, 0xad, 0xfe, 0x0d, 0xa0, 0x89, 0xcd,
                                     0xf6, 0x34, 0x90, 0x4f, 0xd5, 0x9f, 0x71, 0x00};

int main(void) {
    int status = program_main();
/* This machine's `long` has more than the 32 bits that the program needs. */
#ifndef VB_HOST
    struct random random;
    md5_InitRandomStruct(&random);
    if (memcmp(random.state, expected, 16) != 0) {
        return 1;
    }
#endif
    return status;
}
