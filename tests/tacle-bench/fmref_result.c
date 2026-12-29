#include "print.h"

/* The signal after each step. */
extern struct {
    float values[200];
    int first, count;
} fmref_fb1, fmref_fb2, fmref_fb3, fmref_fb4;

#define PRINT(buffer)                                                              \
    for (int i = 0; i < (buffer).count; i++) {                                     \
        vb_f32_nl((buffer).values[i]);                                             \
    }

int main(void) {
    int status = program_main();
    PRINT(fmref_fb1)
    PRINT(fmref_fb2)
    PRINT(fmref_fb3)
    PRINT(fmref_fb4)
    return status;
}
