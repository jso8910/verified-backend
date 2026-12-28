/* The parts of a board and of the C library that Embench needs and that
   tests/c/runtime.c does not have. */
#include <ctype.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

void initialise_board(void) {}
void start_trigger(void) {}
void stop_trigger(void) {}

/* The simulator and QEMU report a program that never ends. */
void abort(void) {
    for (;;) {
    }
}

size_t strlen(const char *s) {
    const char *end = s;
    while (*end != '\0') {
        end++;
    }
    return (size_t)(end - s);
}

char *strchr(const char *s, int c) {
    for (;; s++) {
        if (*s == (char)c) {
            return (char *)s;
        }
        if (*s == '\0') {
            return NULL;
        }
    }
}

int isdigit(int c) {
    return c >= '0' && c <= '9';
}

int isxdigit(int c) {
    int lower = tolower(c);
    return isdigit(c) || (lower >= 'a' && lower <= 'f');
}

int isspace(int c) {
    return c == ' ' || (c >= '\t' && c <= '\r');
}

int tolower(int c) {
    return c >= 'A' && c <= 'Z' ? c - 'A' + 'a' : c;
}

/* The square root, rounded down to a whole number. That is all that wikisort
   uses. */
double sqrt(double x) {
    uint32_t root = 0;
    for (uint32_t bit = 1u << 31; bit != 0; bit >>= 1) {
        uint64_t larger = root | bit;
        if ((double)(larger * larger) <= x) {
            root |= bit;
        }
    }
    return root;
}
