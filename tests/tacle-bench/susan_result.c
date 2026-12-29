#include "print.h"

/* The memory that its own `malloc` hands out, with the images. */
extern char susan_simulated_heap[30000];

int main(void) {
    int status = program_main();
    print_bytes(susan_simulated_heap, sizeof susan_simulated_heap);
    return status;
}
