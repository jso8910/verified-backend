#ifndef VB_RUNTIME_H
#define VB_RUNTIME_H

#include <limits.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef VB_HOST
#include <stdio.h>
#include <string.h>
#else
void *memcpy(void *dst, const void *src, size_t n);
void *memmove(void *dst, const void *src, size_t n);
void *memset(void *dst, int c, size_t n);
int memcmp(const void *a, const void *b, size_t n);
/* Ends the program. */
void vb_finish(uint32_t status);
#endif

#define VB_NOINLINE __attribute__((noinline))
#define VB_ARRAY_LEN(a) (sizeof(a) / sizeof((a)[0]))

/* Output through vb_output (or putchar when VB_HOST is defined). */
void vb_putc(char c);
void vb_puts(const char *s);
void vb_hex32(uint32_t v);
void vb_hex64(uint64_t v);
void vb_hex32_nl(uint32_t v);
void vb_hex64_nl(uint64_t v);
void vb_f32(float v);
void vb_f64(double v);
void vb_f32_nl(float v);
void vb_f64_nl(double v);

/* Mixing helper without multiplication or division. */
static inline uint32_t vb_rotl32(uint32_t x, unsigned n) {
    return (x << (n & 31u)) | (x >> ((32u - n) & 31u));
}

static inline uint32_t vb_rotr32(uint32_t x, unsigned n) {
    return (x >> (n & 31u)) | (x << ((32u - n) & 31u));
}

void vb_hash_u32(uint32_t *h, uint32_t v);
void vb_hash_u64(uint32_t *h, uint64_t v);

/* Deterministic xorshift32 (seed must be non-zero); no multiply or divide. */
uint32_t vb_rng_next(uint32_t *state);

/* Exact bit conversions via memcpy. */
uint32_t vb_f32_bits(float v);
uint64_t vb_f64_bits(double v);
float vb_bits_f32(uint32_t b);
double vb_bits_f64(uint64_t b);

/* Opaque identity helpers to keep test inputs unknown to the optimizer. */
uint32_t vb_u32(uint32_t v);
int32_t vb_i32(int32_t v);
uint64_t vb_u64(uint64_t v);
int64_t vb_i64(int64_t v);
float vb_in_f32(float v);
double vb_in_f64(double v);
void *vb_ptr(void *p);

#endif
