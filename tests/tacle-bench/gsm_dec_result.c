#include "print.h"

/* The 20 decoded frames. The program itself checks only that the data has the right
   format. */
extern short gsm_dec_pcmdata[20 * 160];

int main(void) {
    int status = program_main();
    PRINT_ALL(gsm_dec_pcmdata, 20 * 160);
    return status;
}
