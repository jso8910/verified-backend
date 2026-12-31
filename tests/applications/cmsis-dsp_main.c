/* Controls a motor with the fixed-point functions of CMSIS-DSP: it filters the measured
   speed, and a PID controller calculates the new power. */
#include "../c/runtime.h"

#include <dsp/controller_functions.h>
#include <dsp/filtering_functions.h>

#define REPEATS 700
#define BLOCK 32
#define TAPS 24

/* A low-pass filter with a limit of 0.12 of the sampling rate. */
static const q15_t taps[TAPS] = {
    50, 96, 124, 35, -268, -702, -912, -399, 1153, 3548, 6035, 7624,
    7624, 6035, 3548, 1153, -399, -912, -702, -268, 35, 124, 96, 50,
};
/* Two Butterworth filters, one after the other, with a limit of 0.08 of the sampling
   rate. The numbers are half as large as in the formula, so the shift below is 1. */
static const q31_t stages[10] = {
    49533645, 99067291, 49533645, 1403686611, -528079369,
    49533645, 99067291, 49533645, 1403686611, -528079369,
};

int main(void) {
    static q15_t measured[BLOCK], smooth[BLOCK], fir_state[TAPS + BLOCK];
    static q31_t input[BLOCK], speeds[BLOCK], biquad_state[8];
    arm_fir_instance_q15 fir;
    arm_biquad_casd_df1_inst_q31 biquad;
    /* The numbers of the controller are parts of 2^31. */
    arm_pid_instance_q31 controller = {.Kp = 0x18000000, .Ki = 0x02000000, .Kd = 0x04000000};
    if (arm_fir_init_q15(&fir, TAPS, taps, fir_state, BLOCK) != ARM_MATH_SUCCESS) {
        return 1;
    }
    arm_biquad_cascade_df1_init_q31(&biquad, 2, stages, biquad_state, 1);
    arm_pid_init_q31(&controller, 1);

    uint32_t hash = 1, random = vb_u32(2654435769u);
    q31_t speed = 0, power = 0;
    for (int i = 0; i < REPEATS; i++) {
        q31_t wanted = (i / 8 & 1) ? 0x08000000 : 0x10000000;
        for (int j = 0; j < BLOCK; j++) {
            /* A motor that follows its power slowly, and a noisy sensor. */
            speed += (power - speed) / 64;
            int32_t noise = (int32_t)(vb_rng_next(&random) >> 23) - 256;
            measured[j] = (q15_t)((speed >> 16) + noise);
        }
        arm_fir_q15(&fir, measured, smooth, BLOCK);
        for (int j = 0; j < BLOCK; j++) {
            input[j] = (q31_t)smooth[j] * 65536;
        }
        arm_biquad_cascade_df1_q31(&biquad, input, speeds, BLOCK);
        for (int j = 0; j < BLOCK; j++) {
            if (j % 4 == 3) {
                power = arm_pid_q31(&controller, wanted - speeds[j]);
                /* The controller must not count further than the motor can go. */
                if (power > 0x30000000 || power < 0) {
                    power = power < 0 ? 0 : 0x30000000;
                    controller.state[2] = power;
                }
            }
            vb_hash_u32(&hash, (uint32_t)speeds[j]);
        }
        vb_hash_u32(&hash, (uint32_t)power);
    }
    vb_hex32_nl(hash);
    return 0;
}
