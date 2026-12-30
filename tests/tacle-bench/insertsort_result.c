#include "print.h"

/* The program itself checks only their sum, so not their order. */
extern unsigned int insertsort_a[11];

int main(void) {
    int status = program_main();
    PRINT_ALL(insertsort_a, 11);
    return status;
}
