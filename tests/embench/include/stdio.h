/* Only names. The programs print nothing, so linking fails if one is used. */
#ifndef VB_STDIO_H
#define VB_STDIO_H
#include <stddef.h>

int printf(const char *format, ...);
int puts(const char *s);
#endif
