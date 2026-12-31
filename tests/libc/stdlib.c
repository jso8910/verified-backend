#include <ctype.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

/* In tests/c/runtime.c. */
void vb_finish(uint32_t status);

void exit(int status) {
    vb_finish((uint32_t)status);
    __builtin_unreachable();
}

/* The status that a shell shows for a program that aborts. */
void abort(void) {
    vb_finish(134);
    __builtin_unreachable();
}

int abs(int x) {
    return x < 0 ? -x : x;
}

int atoi(const char *s) {
    while (isspace((unsigned char)*s)) {
        s++;
    }
    int is_negative = *s == '-';
    s += is_negative || *s == '+';
    /* The lowest number has no positive one. */
    int value = 0;
    for (; isdigit((unsigned char)*s); s++) {
        value = value * 10 - (*s - '0');
    }
    return is_negative ? value : -value;
}

/* Memory is never used again. The programs are too short to need it. */
static _Alignas(max_align_t) char heap[1 << 20];
static size_t used;

/* The size of a block is right before it, in as much space as keeps the block
   aligned. */
enum { HEADER = _Alignof(max_align_t) < 4 ? 4 : _Alignof(max_align_t) };

static size_t *size_of(void *block) {
    return (size_t *)((char *)block - HEADER);
}

void *malloc(size_t size) {
    if (size > sizeof heap) {
        return NULL;
    }
    size_t needed = HEADER + (size + HEADER - 1) / HEADER * HEADER;
    if (needed > sizeof heap - used) {
        return NULL;
    }
    void *block = heap + used + HEADER;
    used += needed;
    *size_of(block) = size;
    return block;
}

void *calloc(size_t count, size_t size) {
    size_t total;
    if (__builtin_mul_overflow(count, size, &total)) {
        return NULL;
    }
    /* It is still zero, because no memory is used twice. */
    return malloc(total);
}

void *realloc(void *old, size_t size) {
    void *block = malloc(size);
    if (block != NULL && old != NULL) {
        size_t before = *size_of(old);
        memcpy(block, old, before < size ? before : size);
    }
    return block;
}

void free(void *block) {
    (void)block;
}

void qsort(void *array, size_t count, size_t size,
           int (*compare)(const void *, const void *)) {
    char *first = array;
    char *end = first + count * size;
    for (char *next = first; next != end; next += size) {
        for (char *a = next; a != first && compare(a - size, a) > 0; a -= size) {
            for (size_t i = 0; i < size; i++) {
                char byte = a[i];
                a[i] = a[i - size];
                a[i - size] = byte;
            }
        }
    }
}
