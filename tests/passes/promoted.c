/* Calculations with 8 and 16 bits whose results are compared, which TypePromotion can move to
   a whole register. Many of them overflow, and then the promoted one must still be right. */
#include "runtime.h"

/* Each condition is a function of its own, because TypePromotion promotes everything that is
   connected, or nothing. */
#define CONDITIONS(CONDITION)                                                                    \
    CONDITION(0, (U)(a - 49) < 3)                                                                \
    CONDITION(1, (U)(a + 200) < 100)                                                             \
    CONDITION(2, (U)(a - b) < c)                                                                 \
    CONDITION(3, (U)(a + b) > c)                                                                 \
    CONDITION(4, (U)(a + b) == c)                                                                \
    CONDITION(5, (U)(a + 1) == 0)                                                                \
    CONDITION(6, (U)(a - 1) > (U)-3)                                                             \
    CONDITION(7, (U)-a <= b)                                                                     \
    CONDITION(8, (U)~a < b)                                                                      \
    CONDITION(9, (U)(a << 1) > b)                                                                \
    CONDITION(10, (U)((U)(a + b) >> 1) < c)                                                      \
    CONDITION(11, (U)(a * 3) >= b)                                                               \
    CONDITION(12, (U)((a ^ b) & 0x7e) != c)                                                      \
    CONDITION(13, (U)((U)(a - 5) - 7) < 9)                                                       \
    CONDITION(14, (U)(a - 3) < 200 && (U)(a - 3) > b)                                            \
    CONDITION(15, (U)((a >> 2) - 4) <= 100)                                                      \
    CONDITION(16, (U)((a | 1) + 2) > (b & 0x3c))                                                 \
    CONDITION(17, (S)(a + 100) < 20)                                                             \
    CONDITION(18, (S)(a - b) < (S)c)                                                             \
    CONDITION(19, (S)(a + b) >= 0)                                                               \
    CONDITION(20, (U)(a + 3) < 9 && (S)(a + 3) > 2)                                              \
    CONDITION(21, (U)(a - 3) > 77 || (S)(a - 3) > (S)c)                                          \
    CONDITION(22, ((U)(a - 60) < 20 ? (U)(a - 60) : (U)(b - 1)) < c)

/* Each function gets the same numbers, for the types of both sizes. */
#define FUNCTIONS(U, S, BITS)                                                                    \
    /* The same number, compared and then extended in both ways. */                              \
    VB_NOINLINE uint32_t extended##BITS(U a, U b) {                                              \
        U less = (U)(a - 20), sum = (U)(a + b);                                                  \
        uint32_t r = less < 50 ? less : (uint32_t)(S)less << 8;                                  \
        return sum > 77 ? r ^ (uint32_t)(S)sum << 8 : r ^ (uint32_t)sum << 4;                    \
    }                                                                                            \
    /* They count past the largest number, or below 0. */                                        \
    VB_NOINLINE uint32_t up##BITS(U from, U to) {                                                \
        uint32_t sum = 0;                                                                        \
        for (U i = from; i != to; i++) sum = sum * 3 + i;                                        \
        return sum;                                                                              \
    }                                                                                            \
    VB_NOINLINE uint32_t down##BITS(U from, U by) {                                              \
        uint32_t rounds = 0;                                                                     \
        U i = from;                                                                              \
        do {                                                                                     \
            rounds += i;                                                                         \
            i -= by;                                                                             \
        } while (i < from && rounds < 100000);                                                   \
        return rounds ^ i;                                                                       \
    }                                                                                            \
    VB_NOINLINE uint32_t steps##BITS(const U *numbers, U count) {                                \
        uint32_t found = 0;                                                                      \
        U last = 0;                                                                              \
        for (U i = 0; i < count; i += 3) {                                                       \
            U next = (U)(numbers[i % 8] + last);                                                 \
            if (next < last) found += 0x10000;                                                   \
            last = next > 100 ? (U)(next - 50) : next;                                           \
            found += last;                                                                       \
        }                                                                                        \
        return found;                                                                            \
    }                                                                                            \
    /* Counters that LLVM promotes, because they never overflow. */                              \
    VB_NOINLINE uint32_t sevens##BITS(const U *numbers) {                                        \
        uint32_t sum = 0;                                                                        \
        for (unsigned i = 0; i < 8; i++)                                                         \
            for (U left = numbers[i] & 0x3f; left > 9; sum += left) left -= 7;                   \
        return sum;                                                                              \
    }                                                                                            \
    VB_NOINLINE uint32_t halved##BITS(U from) {                                                  \
        uint32_t sum = 1;                                                                        \
        for (U i = from; i != 0; i >>= 1) sum = sum * 3 + i;                                     \
        return sum;                                                                              \
    }                                                                                            \
    VB_NOINLINE uint32_t choice##BITS(U a) {                                                     \
        switch ((U)(a - 2)) {                                                                    \
        case 0: return 10;                                                                       \
        case 1: return 21;                                                                       \
        case 5: return 32;                                                                       \
        case (U)-1: return 43;                                                                   \
        case (U)-2: return 54;                                                                   \
        default: return 65;                                                                      \
        }                                                                                        \
    }                                                                                            \
    static void check##BITS(const U *all, unsigned count) {                                      \
        uint32_t h = 0;                                                                          \
        for (unsigned i = 0; i < count; i++) {                                                   \
            vb_hash_u32(&h, choice##BITS(all[i]));                                               \
            vb_hash_u32(&h, sevens##BITS(all + i / 2));                                          \
            vb_hash_u32(&h, halved##BITS(all[i]));                                               \
            vb_hash_u32(&h, up##BITS(all[i], (U)(all[i] + 20)));                                 \
            vb_hash_u32(&h, down##BITS(all[i], (U)(all[i] / 4 + 1)));                            \
            vb_hash_u32(&h, steps##BITS(all, (U)(all[i] & 63)));                                 \
            for (unsigned j = 0; j < count; j++) {                                               \
                vb_hash_u32(&h, extended##BITS(all[i], all[j]));                                 \
                for (unsigned k = 0; k < count; k += 3)                                          \
                    vb_hash_u32(&h, conditions##BITS(all[i], all[j], all[k]));                   \
            }                                                                                    \
            vb_hex32_nl(h);                                                                      \
        }                                                                                        \
    }

#define U uint8_t
#define S int8_t
#define CONDITION(N, IS) VB_NOINLINE uint32_t bytes##N(U a, U b, U c) { return IS ? 5 : 9; }
CONDITIONS(CONDITION)
#undef CONDITION
#define CONDITION(N, IS) r = vb_rotl32(r, 1) ^ bytes##N(a, b, c);
static uint32_t conditions8(U a, U b, U c) {
    uint32_t r = 0;
    CONDITIONS(CONDITION)
    return r;
}
#undef CONDITION
#undef U
#undef S

#define U uint16_t
#define S int16_t
#define CONDITION(N, IS) VB_NOINLINE uint32_t halves##N(U a, U b, U c) { return IS ? 5 : 9; }
CONDITIONS(CONDITION)
#undef CONDITION
#define CONDITION(N, IS) r = vb_rotl32(r, 1) ^ halves##N(a, b, c);
static uint32_t conditions16(U a, U b, U c) {
    uint32_t r = 0;
    CONDITIONS(CONDITION)
    return r;
}
#undef U
#undef S

FUNCTIONS(uint8_t, int8_t, 8)
FUNCTIONS(uint16_t, int16_t, 16)

static const uint8_t all_bytes[] = {0,  1,  2,   3,   5,   7,   12,  27,  28,  47,  49,  51,
                                52, 77, 100, 127, 128, 129, 155, 156, 200, 253, 254, 255};
static const uint16_t all_halves[] = {0,     1,     2,     7,     49,    52,    77,     127,
                                  128,   156,   255,   256,   257,   32667, 32767,  32768,
                                  32769, 65280, 65335, 65336, 65436, 65533, 65534,  65535};

int main(void) {
    check8(all_bytes, VB_ARRAY_LEN(all_bytes));
    check16(all_halves, VB_ARRAY_LEN(all_halves));
    return 0;
}
