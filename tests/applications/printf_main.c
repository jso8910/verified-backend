/* Writes the lines of a log with printf, by Marco Paland: numbers of all kinds, texts,
   tables and a hexadecimal dump. */
#include "../c/runtime.h"

#include <printf.h>

#define REPEATS 18

static uint32_t hash = 1;

/* Where printf writes. */
void _putchar(char c) {
    vb_hash_u32(&hash, (uint8_t)c);
}

typedef struct {
    uint32_t characters;
    char line[64];
} screen;

/* A display with lines of 64 characters. */
static void show(char c, void *argument) {
    screen *s = argument;
    s->line[s->characters++ % sizeof s->line] = c;
}

static void write_log(uint32_t round, uint32_t *random) {
    static const char *const levels[] = {"debug", "info", "warning", "error"};
    static const char *const parts[] = {"pump", "valve", "heater", "radio", "battery"};
    uint32_t seconds = 86000 + 977 * round;
    for (size_t i = 0; i < VB_ARRAY_LEN(parts); i++) {
        uint32_t r = vb_rng_next(random);
        seconds += r & 63;
        printf("%02u:%02u:%02u.%03u [%-7s] %s: ", (unsigned)(seconds / 3600 % 24),
               (unsigned)(seconds / 60 % 60), (unsigned)(seconds % 60),
               (unsigned)((r >> 6) % 1000), levels[r >> 30], parts[i]);
        int32_t tenths = (int32_t)(r >> 16 & 1023) - 300;
        printf("%s%d.%d C, %5u rpm, %+d%%, state 0x%04x\n", tenths < 0 ? "-" : "",
               (int)((tenths < 0 ? -tenths : tenths) / 10),
               (int)((tenths < 0 ? -tenths : tenths) % 10), (unsigned)(r >> 20),
               (int)(int8_t)r, (unsigned)(r & 0xffff));
    }
}

static void write_dump(uint32_t *random) {
    uint8_t bytes[32];
    for (size_t i = 0; i < sizeof bytes; i++) {
        bytes[i] = (uint8_t)(vb_rng_next(random) >> 9);
    }
    for (size_t i = 0; i < sizeof bytes; i += 16) {
        printf("%08X ", (unsigned)(0x20000000 + i));
        for (size_t j = 0; j < 16; j++) {
            printf(" %02x", bytes[i + j]);
        }
        printf("  ");
        for (size_t j = 0; j < 16; j++) {
            bool is_shown = bytes[i + j] >= ' ' && bytes[i + j] < 127;
            printf("%c", is_shown ? bytes[i + j] : '.');
        }
        printf("\n");
    }
}

int main(void) {
    static screen display;
    uint32_t random = vb_u32(88172645u);
    uint64_t energy = 123456789012ull;
    for (uint32_t round = 0; round < REPEATS; round++) {
        write_log(round, &random);
        write_dump(&random);

        /* A message for another device, which may be too long for its buffer. */
        char message[48];
        energy += (uint64_t)vb_rng_next(&random) << 4;
        int length = snprintf(message, sizeof message, "{\"energy\":%llu,\"id\":\"%.4s\",\"n\":%lu}",
                              (unsigned long long)energy, "meter", (unsigned long)round);
        vb_hash_u32(&hash, (uint32_t)length);
        for (const char *c = message; *c != '\0'; c++) {
            vb_hash_u32(&hash, (uint8_t)*c);
        }
        fctprintf(show, &display, "|%*d|%-*d|%.3d|%#o|%10.4s|", 8, (int)(random >> 8), 6,
                  -(int)round, (int)(round & 15), (unsigned)(random & 0777), "status");
    }
    for (size_t i = 0; i < sizeof display.line; i++) {
        vb_hash_u32(&hash, (uint8_t)display.line[i]);
    }
    vb_hash_u32(&hash, display.characters);
    vb_hex32_nl(hash);
    return 0;
}
