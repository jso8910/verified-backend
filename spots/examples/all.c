typedef unsigned char u8; typedef unsigned short u16; typedef unsigned u32; typedef unsigned long long u64;
typedef signed char s8; typedef short s16; typedef long long s64;
/* a comparison becomes a mask */
u32 mask_of_bool(u32 a, u32 m, u32 *q) { u32 t = a >= m; *q = *q * 2 + t; return a - (t ? m : 0); }
/* the loop counter is used again after it was increased */
u32 loop_copy(const char *s) { u32 n = 0; while (s[n]) ++n; return n; }
void swap_bytes(u8 *a, u8 *b, u8 *end) { do { u8 t = *a; *a++ = *b; *b++ = t; } while (b != end); }
/* the sign of a byte that is used unsigned too */
u32 walk(const u8 *p) { u8 c = 0; do { c = p[c]; } while (!(c & 0x80)); return c; }
/* the sign of a 64-bit number as a mask */
u64 sign_mask(u64 r, u64 d, u32 *carry) { u64 s = (u64)((s64)(d - r - 1) >> 63); *carry = s & 1; return r - (d & s); }
/* quotient and remainder of 64 bits */
u64 quotient_and_remainder(u64 a, u64 b, u64 *r) { *r = a % b; return a / b; }
u64 by_constant(u64 a) { return a / 10; }
u32 digit(u64 a) { return a % 10; }
/* a call at the end */
int callee(int); int tail(int x) { return callee(x + 1); }
/* a saturating addition of 16 bits */
s16 saturated(s16 a, s16 b) { int s = a + b; return s > 32767 ? 32767 : s < -32768 ? -32768 : s; }
/* 1 or -1 */
int plus_or_minus(u32 x) { x &= 1; return x ? 1 : -1; }
/* one byte of a word in memory */
void bytes(u8 *out, const u32 *w) { out[0] = *w; out[1] = *w >> 8; out[2] = *w >> 16; out[3] = *w >> 24; }
/* a float constant */
float half(float x) { return x * 0.3f; }
/* an address with a constant part that is used twice */
void twice(u8 *base, u32 i) { base[i - 1] = base[i - 1] + 5; }
/* is it divisible */
int every_1000(u32 x) { return x % 1000 == 999; }
/* only a rare path calls */
void rare(void); int early(int *p, u32 n) { if (n > 512) { rare(); return 0; } return p[0] + (int)n; }
/* stores words and compares the rest */
void fill(u32 *p, u32 v, u32 n) { for (; n >= 4; n -= 4) *p++ = v; }
/* a shift of 64 bits by a variable number, a product of 32 x 32 bits */
s64 shifted(s64 x, u32 n) { return x >> (n & 63); }
s64 one_shifted(u32 n) { return 1ll << (n - 1); }
/* the sign extension of one bit */
int bit(u32 x) { return -(int)(x >> 31) ; }
int compare_doubles(double a, double b) { return a < b; }
void copy12(u8 *a, const u8 *b) { __builtin_memcpy(a, b, 12); }
struct S { short a[6]; }; void move(struct S *s) { __builtin_memmove(s->a + 1, s->a, 10); }
