#include "print.h"

/* What the program sorts. It checks only four values itself. */
extern uint8_t quicksort_strings[681][20];
extern struct {
    unsigned int x, y, z;
    double distance;
} quicksort_vectors[1000];

int main(void) {
    int status = program_main();
    PRINT_ALL(quicksort_strings[0], 681 * 20);
    for (int i = 0; i < 1000; i++) {
        PRINT_ALL(&quicksort_vectors[i].x, 3);
    }
    return status;
}
