#include "merged_kinds.h"

int weak_here = 60, weak_there = 70;
int tentative_here = 80, tentative_there = 90;

int *address_of_shared(void) { return &shared; }

void change_from_outside(void) {
    shared -= 100;
    other += shared;
    byte ^= 0x55;
    aligned += 7;
    changing = changing - 3;
    weak_here -= 9;
    in_section_b += 11;
    zero_b += 13;
}

uint32_t hash_of_all(void) {
    uint32_t hash = 0;
    const int all[] = {shared,         other,           (unsigned char)byte,
                       aligned,        changing,        weak_here,
                       weak_there,     tentative_here,  tentative_there,
                       in_section_a,   in_section_b,    zero_a,
                       zero_b,         constant_a,      constant_b};
    for (unsigned i = 0; i < VB_ARRAY_LEN(all); i++)
        vb_hash_u32(&hash, (uint32_t)all[i]);
    return hash;
}
