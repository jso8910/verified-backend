#include "print.h"

/* The program itself checks only one of them. */
extern uint8_t duff_target[100];

int main(void) {
    int status = program_main();
    PRINT_ALL(duff_target, 100);
    return status;
}
