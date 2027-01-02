/* More small examples of our own: loops that the first ones did not show. */
typedef unsigned u32; typedef unsigned char u8; typedef unsigned short u16; typedef unsigned long long u64; typedef long long s64; typedef short s16;
/* a remainder, bit by bit, with a counter of 64 bits */
u64 bits(u64 r, u64 q, u64 m) {
    for (s64 i = 1; i <= 64; i++) {
        s64 sign = (s64)r >> 63;
        r = r << 1 | q >> 63; q <<= 1;
        if ((r | (u64)sign) >= m) { r -= m; q++; }
    }
    return r ^ q;
}
/* the same with 32 bits */
u32 bits32(u32 r, u32 q, u32 m) {
    for (int i = 0; i < 32; i++) {
        r = r << 1 | q >> 31; q <<= 1;
        if (r >= m) { r -= m; q++; }
    }
    return r ^ q;
}
/* both conditions as numbers */
int both(u32 a, u32 b) { return (a == 0) & (b < 64); }
int both_64(u64 a) { return a < 64; }
u32 mask(u32 a, u32 b, u32 x, u32 y) { int c = a >= b; return (c ? x : 0) + (c ? y : 0) + (u32)c; }
/* words with an index that counts up, and the rest */
__attribute__((no_builtin)) void *set(void *dst, int c, u32 n) {
    u8 *d = dst; u8 byte = (u8)c; u32 i = 0;
    if (((u32)d & 3) == 0) {
        u32 pair = (u32)byte << 8 | byte, all = pair << 16 | pair;
        for (; n - i >= 4; i += 4) *(u32 *)(d + i) = all;
    }
    for (; i < n; i++) d[i] = byte;
    return dst;
}
/* only the loop */
__attribute__((no_builtin)) u32 set_words(u8 *d, u32 v, u32 n) { u32 i = 0; for (; n - i >= 4; i += 4) *(u32 *)(d + i) = v; return i; }
__attribute__((no_builtin)) void swap(u8 *a, u8 *b, u32 n) { do { u8 t = *a; *a++ = *b; *b++ = t; } while (--n > 0); }
__attribute__((no_builtin)) u32 length(const char *s) { u32 n = 0; while (s[n]) n++; return n; }
/* a sum that is limited to 16 bits, in a loop as a filter has it */
void filter(s16 *u, const s16 *r, int n, int d) { for (int i = 0; i < n; i++) { int s = u[i] + ((r[i] * d + 16384) >> 15); u[i] = s > 32767 ? 32767 : s < -32768 ? -32768 : s; } }
void big_endian(u8 *p, const u32 *s) { for (int i = 0; i < 4; i++) { p[i] = s[0] >> (24 - 8 * i); p[i + 4] = s[1] >> (24 - 8 * i); } }
