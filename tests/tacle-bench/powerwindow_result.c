#include "print.h"

/* What each of the four windows does at the end. All members are single bytes. */
extern struct { uint8_t out[11]; } powerwindow_PW_Control_DRV_Y;
extern struct { uint8_t out[5]; } powerwindow_PW_Control_PSG_Front_Y,
    powerwindow_PW_Control_PSG_BackL_Y, powerwindow_PW_Control_PSG_BackR_Y;

int main(void) {
    int status = program_main();
    PRINT_ALL(powerwindow_PW_Control_DRV_Y.out, 11);
    PRINT_ALL(powerwindow_PW_Control_PSG_Front_Y.out, 5);
    PRINT_ALL(powerwindow_PW_Control_PSG_BackL_Y.out, 5);
    PRINT_ALL(powerwindow_PW_Control_PSG_BackR_Y.out, 5);
    return status;
}
