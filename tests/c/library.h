/* Prints what the functions of stdio.h write, for library.c and library_wide.c. */
#include "runtime.h"

#include <stdio.h>

static char text[80];

/* Prints a text and the length that a function returned for it. */
static void show(int length) {
    vb_puts(text);
    vb_putc('|');
    vb_hex32_nl((uint32_t)length);
}

#define SHOW(...) show(snprintf(text, sizeof text, __VA_ARGS__))
