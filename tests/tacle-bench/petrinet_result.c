#include "print.h"

/* The state of the net, which has no marks, so nothing may change. The program itself
   checks only that the sum of these numbers is 0. */
extern volatile int petrinet_P1_is_marked, petrinet_P2_is_marked, petrinet_P3_is_marked;
extern volatile long petrinet_P1_marking_member_0[3], petrinet_P2_marking_member_0[5],
    petrinet_P3_marking_member_0[6];

int main(void) {
    int status = program_main();
    vb_hex32_nl(petrinet_P1_is_marked);
    PRINT_ALL(petrinet_P1_marking_member_0, 3);
    vb_hex32_nl(petrinet_P2_is_marked);
    PRINT_ALL(petrinet_P2_marking_member_0, 5);
    vb_hex32_nl(petrinet_P3_is_marked);
    PRINT_ALL(petrinet_P3_marking_member_0, 6);
    return status;
}
