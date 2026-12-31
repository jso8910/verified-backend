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
    /* Not the vectors themselves, because their distances are floating-point numbers. */
    for (int i = 0; i < 1000; i++) {
        unsigned int vector[3] = {quicksort_vectors[i].x, quicksort_vectors[i].y,
                                  quicksort_vectors[i].z};
        PRINT_ALL(vector, 3);
    }
    return status;
}
