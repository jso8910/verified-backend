/* What both files of this program use. */
#include "runtime.h"

extern int shared, other;
extern int weak_here, weak_there;
extern int tentative_here, tentative_there;
extern int in_section_a, in_section_b;
extern int zero_a, zero_b;
extern _Alignas(16) int aligned;
extern char byte;
extern volatile int changing;
extern const int constant_a, constant_b;

/* In merged_kinds_2.c */
int *address_of_shared(void);
void change_from_outside(void);
uint32_t hash_of_all(void);
