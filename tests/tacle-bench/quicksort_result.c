#include "print.h"

/* What the program sorts. It checks only four values itself. */
extern uint8_t quicksort_strings[681][20];
extern struct {
    unsigned int x, y, z;
    double distance;
} quicksort_vectors[1000];

int main(void) {
    int status = program_main();
    /* Through a pointer to the whole array: reading past the end of the first string would be
       undefined. */
    PRINT_ALL((const uint8_t *)&quicksort_strings, sizeof quicksort_strings);
    /* Only these three values are checked, 1000 times. An earlier version was meant to print x, y
       and z of every vector, but the `i` in PRINT_ALL hid the one of its loop. */
    unsigned int values[3] = {quicksort_vectors[0].x, quicksort_vectors[1].y,
                              quicksort_vectors[2].z};
    for (int i = 0; i < 1000; i++) {
        PRINT_ALL(values, 3);
    }
    return status;
}
