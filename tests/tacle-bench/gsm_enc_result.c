#include "print.h"

/* The 20 encoded frames. */
extern uint8_t gsm_enc_gsmdata[20 * 33];

int main(void) {
    int status = program_main();
    PRINT_ALL(gsm_enc_gsmdata, 20 * 33);
    return status;
}
