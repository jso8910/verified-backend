/* Variables of all kinds, some of which GlobalMerge merges. The other file uses them by
   their names, and replaces those that may be replaced. */
#include "merged_kinds.h"

int shared = 1, other = 2;
char byte = 3;
_Alignas(16) int aligned = 4;
volatile int changing = 5;
/* The other file defines these too, and its definitions count. */
__attribute__((weak)) int weak_here = 6, weak_there = 7;
/* With -fcommon, the other file gives these their value. */
int tentative_here, tentative_there;
__attribute__((section(".data.own"))) int in_section_a = 8, in_section_b = 9;
/* Not in .data. */
int zero_a = 0, zero_b = 0;
const int constant_a = 10, constant_b = 11;
static int hidden_a = 12, hidden_b = 13;
__attribute__((used)) static int kept_a = 14, kept_b = 15;

/* Uses all of them together, which is the condition for merging. */
VB_NOINLINE int use(int by) {
    shared += by;
    other ^= shared;
    byte += (char)by;
    aligned -= by;
    changing = changing + by;
    weak_here += by;
    weak_there -= by;
    tentative_here += by;
    tentative_there -= by;
    in_section_a += by;
    in_section_b -= in_section_a;
    zero_a += by;
    zero_b -= zero_a;
    hidden_a += by;
    hidden_b ^= hidden_a;
    kept_a += by;
    kept_b ^= kept_a;
    return constant_a * by + constant_b;
}

/* C says that two variables have different addresses, and that a pointer just behind an
   array can be equal to the next one, so nothing is printed about that. */
VB_NOINLINE uint32_t addresses(const int *const *all, unsigned count) {
    uint32_t equal = 0;
    for (unsigned i = 0; i < count; i++)
        for (unsigned j = 0; j < count; j++)
            equal = (equal << 1 | equal >> 31) ^ (all[i] == all[j]);
    return equal;
}

int main(void) {
    for (int i = 0; i < 3; i++) {
        vb_hex32_nl((uint32_t)use(vb_i32(i + 20)));
        vb_hex32_nl(hash_of_all());
        change_from_outside();
    }
    vb_hex32_nl((uint32_t)(hidden_a ^ hidden_b));
    vb_hex32_nl((uint32_t)(kept_a ^ kept_b));
    const int *all[] = {&shared,       &other,        &aligned,  &weak_here,
                        &in_section_a, &in_section_b, &zero_a,   &zero_b,
                        &hidden_a,     &hidden_b,     &kept_a,   &kept_b,
                        &constant_a,   &constant_b,   &shared,   address_of_shared()};
    vb_hex32_nl(addresses(all, VB_ARRAY_LEN(all)));
    vb_hex32_nl((uint32_t)(&shared == address_of_shared()));
    vb_hex32_nl((uint32_t)((uintptr_t)&aligned % 16));
    return 0;
}
