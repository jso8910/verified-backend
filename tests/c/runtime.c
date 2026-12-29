#include "runtime.h"

#ifdef __clang__
#define VB_NO_BUILTIN __attribute__((no_builtin))
#else
#define VB_NO_BUILTIN
#endif

#ifndef VB_HOST
#ifdef VB_SYSCALL_EXIT
/* For QEMU, which stands in for Linux. In qemu/. */
uint32_t vb_syscall(uint32_t number, uint32_t a, uint32_t b, uint32_t c);

static void vb_put_byte(uint8_t byte) {
    vb_syscall(VB_SYSCALL_WRITE, 1, (uint32_t)&byte, 1);
}

void vb_finish(uint32_t status) {
    vb_syscall(VB_SYSCALL_EXIT, status, 0, 0);
}
#else
extern volatile uint8_t vb_output;
extern volatile uint32_t vb_exit;

static void vb_put_byte(uint8_t byte) {
    vb_output = byte;
}

void vb_finish(uint32_t status) {
    vb_exit = status;
}
#endif

/* Some programs read the arguments. The others ignore them. */
int main(int argc, char **argv);

/* Entry point: crates/sim or QEMU sets the stack pointer before. */
__attribute__((section(".text._start"), noreturn))
void _start(void) {
    static char *arguments[] = {"program", NULL};
    vb_finish((uint32_t)main(1, arguments));
    for (;;) {
    }
}

VB_NO_BUILTIN
void *memcpy(void *dst, const void *src, size_t n) {
    uint8_t *d = (uint8_t *)dst;
    const uint8_t *s = (const uint8_t *)src;
    for (size_t i = 0; i < n; i++) {
        d[i] = s[i];
    }
    return dst;
}

VB_NO_BUILTIN
void *memmove(void *dst, const void *src, size_t n) {
    uint8_t *d = (uint8_t *)dst;
    const uint8_t *s = (const uint8_t *)src;
    if ((uintptr_t)d < (uintptr_t)s) {
        for (size_t i = 0; i < n; i++) {
            d[i] = s[i];
        }
    } else if ((uintptr_t)d > (uintptr_t)s) {
        for (size_t i = n; i > 0; i--) {
            d[i - 1] = s[i - 1];
        }
    }
    return dst;
}

VB_NO_BUILTIN
void *memset(void *dst, int c, size_t n) {
    uint8_t *d = (uint8_t *)dst;
    uint8_t v = (uint8_t)c;
    for (size_t i = 0; i < n; i++) {
        d[i] = v;
    }
    return dst;
}

VB_NO_BUILTIN
int memcmp(const void *a, const void *b, size_t n) {
    const uint8_t *pa = (const uint8_t *)a;
    const uint8_t *pb = (const uint8_t *)b;
    for (size_t i = 0; i < n; i++) {
        if (pa[i] != pb[i]) {
            return (int)pa[i] - (int)pb[i];
        }
    }
    return 0;
}

/* For ISAs that cannot multiply. compiler-rt has no version in C. */
uint32_t __mulsi3(uint32_t a, uint32_t b) {
    uint32_t product = 0;
    for (; b != 0; b >>= 1) {
        if (b & 1u) {
            product += a;
        }
        a <<= 1;
    }
    return product;
}
#endif

void vb_putc(char c) {
#ifdef VB_HOST
    putchar((unsigned char)c);
#else
    vb_put_byte((uint8_t)c);
#endif
}

void vb_puts(const char *s) {
    while (*s != '\0') {
        vb_putc(*s++);
    }
}

void vb_hex32(uint32_t v) {
    static const char hex[] = "0123456789abcdef";
    for (int shift = 28; shift >= 0; shift -= 4) {
        vb_putc(hex[(v >> shift) & 0xfu]);
    }
}

void vb_hex64(uint64_t v) {
    vb_hex32((uint32_t)(v >> 32));
    vb_hex32((uint32_t)v);
}

void vb_hex32_nl(uint32_t v) {
    vb_hex32(v);
    vb_putc('\n');
}

void vb_hex64_nl(uint64_t v) {
    vb_hex64(v);
    vb_putc('\n');
}

void vb_hash_u32(uint32_t *h, uint32_t v) {
    uint32_t x = *h;
    x = vb_rotl32(x, 7) ^ v;
    x += 0x9e3779b9u;
    *h = x;
}

void vb_hash_u64(uint32_t *h, uint64_t v) {
    vb_hash_u32(h, (uint32_t)v);
    vb_hash_u32(h, (uint32_t)(v >> 32));
}

uint32_t vb_rng_next(uint32_t *state) {
    uint32_t x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    return x;
}

uint32_t vb_f32_bits(float v) {
    uint32_t b;
    memcpy(&b, &v, sizeof b);
    return b;
}

uint64_t vb_f64_bits(double v) {
    uint64_t b;
    memcpy(&b, &v, sizeof b);
    return b;
}

float vb_bits_f32(uint32_t b) {
    float v;
    memcpy(&v, &b, sizeof v);
    return v;
}

double vb_bits_f64(uint64_t b) {
    double v;
    memcpy(&v, &b, sizeof v);
    return v;
}

/* Collapse all NaN payloads and signs to "nan". */
void vb_f32(float v) {
    uint32_t b = vb_f32_bits(v);
    if ((b & 0x7f800000u) == 0x7f800000u && (b & 0x007fffffu) != 0u) {
        vb_puts("nan");
    } else {
        vb_hex32(b);
    }
}

void vb_f64(double v) {
    uint64_t b = vb_f64_bits(v);
    if ((b & 0x7ff0000000000000ull) == 0x7ff0000000000000ull &&
        (b & 0x000fffffffffffffull) != 0ull) {
        vb_puts("nan");
    } else {
        vb_hex64(b);
    }
}

void vb_f32_nl(float v) {
    vb_f32(v);
    vb_putc('\n');
}

void vb_f64_nl(double v) {
    vb_f64(v);
    vb_putc('\n');
}

VB_NOINLINE uint32_t vb_u32(uint32_t v) { return v; }
VB_NOINLINE int32_t vb_i32(int32_t v) { return v; }
VB_NOINLINE uint64_t vb_u64(uint64_t v) { return v; }
VB_NOINLINE int64_t vb_i64(int64_t v) { return v; }
VB_NOINLINE float vb_in_f32(float v) { return v; }
VB_NOINLINE double vb_in_f64(double v) { return v; }
VB_NOINLINE void *vb_ptr(void *p) { return p; }
