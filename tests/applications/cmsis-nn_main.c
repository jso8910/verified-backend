/* A small neural network with 8-bit numbers, with CMSIS-NN: two convolutions, each with
   a maximum of neighbours, a layer that connects everything, and softmax. The weights
   are random numbers, because only the calculations matter. */
#include "../c/runtime.h"

#include <arm_nnfunctions.h>

#define REPEATS 16
#define SIZE 16
#define FIRST 8
#define SECOND 12
#define CLASSES 10
#define FLAT (SIZE / 4 * (SIZE / 4) * SECOND)

static int8_t image[SIZE * SIZE];
static int8_t first_weights[FIRST * 3 * 3], second_weights[SECOND * 3 * 3 * FIRST];
static int8_t last_weights[CLASSES * FLAT];
static int32_t first_bias[FIRST], second_bias[SECOND], last_bias[CLASSES];
static int8_t wide[SIZE * SIZE * SECOND], narrow[SIZE * SIZE * SECOND / 4];
static int16_t buffer[2 * 3 * 3 * SECOND + 64];
static int32_t sums[SECOND + CLASSES];
static uint32_t hash = 1;

static const cmsis_nn_activation all = {-128, 127};

static void fill(int8_t *weights, size_t count, uint32_t *random) {
    for (size_t i = 0; i < count; i++) {
        weights[i] = (int8_t)((vb_rng_next(random) >> 9 & 127) - 63);
    }
}

static void fill_bias(int32_t *bias, size_t count, uint32_t *random) {
    for (size_t i = 0; i < count; i++) {
        bias[i] = (int32_t)(vb_rng_next(random) >> 21) - 1024;
    }
}

/* A convolution of 3 x 3 points, and then the maximum of each 2 x 2 points. */
static bool convolve(const int8_t *input, int32_t size, int32_t channels, const int8_t *weights,
                     const int32_t *bias, int32_t new_channels, int8_t *output) {
    int32_t multipliers[SECOND], shifts[SECOND];
    for (int32_t i = 0; i < new_channels; i++) {
        multipliers[i] = 0x50000000 + i * 0x01234567;
        shifts[i] = -7 - (i & 1);
    }
    cmsis_nn_context context = {buffer, sizeof buffer};
    const cmsis_nn_conv_params parameters = {
        .input_offset = 128,
        .output_offset = -10,
        .stride = {1, 1},
        .padding = {1, 1},
        .dilation = {1, 1},
        .activation = all,
    };
    const cmsis_nn_per_channel_quant_params scale = {multipliers, shifts};
    const cmsis_nn_dims from = {1, size, size, channels}, filter = {new_channels, 3, 3, channels};
    const cmsis_nn_dims biases = {.c = new_channels}, to = {1, size, size, new_channels};
    if (arm_convolve_s8_get_buffer_size(&from, &filter) > (int32_t)sizeof buffer ||
        arm_convolve_s8(&context, &parameters, &scale, &from, input, &filter, weights, &biases,
                        bias, NULL, &to, wide) != ARM_CMSIS_NN_SUCCESS) {
        return false;
    }
    const cmsis_nn_pool_params pool = {.stride = {2, 2}, .activation = all};
    const cmsis_nn_dims window = {1, 2, 2, 1}, half = {1, size / 2, size / 2, new_channels};
    return arm_max_pool_s8(&context, &pool, &to, wide, &window, &half, output) ==
           ARM_CMSIS_NN_SUCCESS;
}

static bool classify(int8_t *result) {
    static int8_t flat[FLAT];
    if (!convolve(image, SIZE, 1, first_weights, first_bias, FIRST, narrow) ||
        !convolve(narrow, SIZE / 2, FIRST, second_weights, second_bias, SECOND, flat)) {
        return false;
    }
    cmsis_nn_context context = {sums, sizeof sums};
    const cmsis_nn_fc_params parameters = {
        .input_offset = 10,
        .output_offset = 4,
        .activation = all,
    };
    const cmsis_nn_per_tensor_quant_params scale = {0x60000000, -9};
    const cmsis_nn_dims from = {1, 1, 1, FLAT}, filter = {FLAT, 1, 1, CLASSES};
    const cmsis_nn_dims to = {1, 1, 1, CLASSES};
    int8_t scores[CLASSES];
    if (arm_fully_connected_s8(&context, &parameters, &scale, &from, flat, &filter, last_weights,
                               &to, last_bias, &to, scores) != ARM_CMSIS_NN_SUCCESS) {
        return false;
    }
    arm_softmax_s8(scores, 1, CLASSES, 1077952576, 22, -248, result);
    for (size_t i = 0; i < CLASSES; i++) {
        vb_hash_u32(&hash, (uint32_t)(uint8_t)scores[i] << 8 | (uint8_t)result[i]);
    }
    return true;
}

int main(void) {
    uint32_t random = vb_u32(1597334677u);
    fill(first_weights, sizeof first_weights, &random);
    fill(second_weights, sizeof second_weights, &random);
    fill(last_weights, sizeof last_weights, &random);
    fill_bias(first_bias, FIRST, &random);
    fill_bias(second_bias, SECOND, &random);
    fill_bias(last_bias, CLASSES, &random);
    for (int i = 0; i < REPEATS; i++) {
        /* A bright bar at another place each time, with noise. */
        for (int y = 0; y < SIZE; y++) {
            for (int x = 0; x < SIZE; x++) {
                int noise = (int)(vb_rng_next(&random) >> 27);
                bool is_bright = ((x + i * y) & 15) < 4;
                image[y * SIZE + x] = (int8_t)(is_bright ? 90 + noise : noise - 100);
            }
        }
        int8_t result[CLASSES];
        if (!classify(result)) {
            return 1;
        }
    }
    vb_hex32_nl(hash);
    return 0;
}
