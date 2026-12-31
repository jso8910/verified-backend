/* Compresses the log of a sensor with heatshrink, a little at a time, as before sending
   it by radio, and decompresses it again. */
#include "../c/runtime.h"

#include <heatshrink_decoder.h>
#include <heatshrink_encoder.h>

#define REPEATS 6
#define LOG_SIZE 2048

static uint8_t text[LOG_SIZE], compressed[2 * LOG_SIZE], decompressed[LOG_SIZE];
static heatshrink_encoder encoder;
static heatshrink_decoder decoder;

static void write_digits(uint8_t *at, uint32_t number, size_t digits) {
    while (digits-- > 0) {
        at[digits] = (uint8_t)('0' + number % 10);
        number /= 10;
    }
}

/* Lines that are similar, as in most logs. */
static void write_log(uint32_t *random) {
    static const char line[] = "12:00:00 temperature=20.0 humidity=40 state=ok\n";
    uint32_t minutes = 0, temperature = 200;
    for (size_t at = 0; at < LOG_SIZE; at += sizeof line - 1) {
        uint8_t next[sizeof line];
        uint32_t r = vb_rng_next(random);
        memcpy(next, line, sizeof line);
        minutes += 1 + (r & 3);
        temperature += (r >> 2 & 7) - 3;
        write_digits(next + 3, minutes % 60, 2);
        write_digits(next + 6, r >> 5 & 31, 2);
        write_digits(next + 21, temperature / 10, 2);
        write_digits(next + 24, temperature % 10, 1);
        write_digits(next + 35, 30 + (r >> 10 & 15), 2);
        size_t left = LOG_SIZE - at;
        memcpy(text + at, next, left < sizeof line - 1 ? left : sizeof line - 1);
    }
}

/* The compressed size, or 0 after an error. */
static size_t compress(void) {
    size_t from = 0, to = 0, count;
    heatshrink_encoder_reset(&encoder);
    for (;;) {
        if (from < LOG_SIZE) {
            size_t part = LOG_SIZE - from < 100 ? LOG_SIZE - from : 100;
            if (heatshrink_encoder_sink(&encoder, text + from, part, &count) != HSER_SINK_OK) {
                return 0;
            }
            from += count;
        }
        if (from == LOG_SIZE && heatshrink_encoder_finish(&encoder) == HSER_FINISH_DONE) {
            return to;
        }
        HSE_poll_res result;
        do {
            result = heatshrink_encoder_poll(&encoder, compressed + to, 32, &count);
            to += count;
        } while (result == HSER_POLL_MORE && to + 32 <= sizeof compressed);
        if (result != HSER_POLL_EMPTY) {
            return 0;
        }
    }
}

/* The decompressed size, or 0 after an error. */
static size_t decompress(size_t size) {
    size_t from = 0, to = 0, count;
    uint8_t part[32];
    heatshrink_decoder_reset(&decoder);
    for (;;) {
        if (from < size) {
            if (heatshrink_decoder_sink(&decoder, compressed + from, size - from, &count) < 0) {
                return 0;
            }
            from += count;
        }
        if (from == size && heatshrink_decoder_finish(&decoder) == HSDR_FINISH_DONE) {
            return to;
        }
        HSD_poll_res result;
        do {
            result = heatshrink_decoder_poll(&decoder, part, sizeof part, &count);
            if (result < 0 || to + count > sizeof decompressed) {
                return 0;
            }
            memcpy(decompressed + to, part, count);
            to += count;
        } while (result == HSDR_POLL_MORE);
    }
}

int main(void) {
    uint32_t hash = 1, random = vb_u32(362436069u);
    for (int i = 0; i < REPEATS; i++) {
        write_log(&random);
        size_t size = compress();
        if (size == 0 || size >= LOG_SIZE) {
            return 1;
        }
        if (decompress(size) != LOG_SIZE || memcmp(decompressed, text, LOG_SIZE) != 0) {
            return 2;
        }
        vb_hash_u32(&hash, (uint32_t)size);
        for (size_t j = 0; j < size; j++) {
            vb_hash_u32(&hash, compressed[j]);
        }
    }
    vb_hex32_nl(hash);
    return 0;
}
