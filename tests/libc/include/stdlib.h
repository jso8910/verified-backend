#ifndef VB_STDLIB_H
#define VB_STDLIB_H
#include <stddef.h>

void abort(void) __attribute__((noreturn));
void exit(int status) __attribute__((noreturn));
int abs(int x);
int atoi(const char *s);
void *malloc(size_t size);
void *calloc(size_t count, size_t size);
void *realloc(void *block, size_t size);
void free(void *block);
void qsort(void *array, size_t count, size_t size,
           int (*compare)(const void *, const void *));
#endif
