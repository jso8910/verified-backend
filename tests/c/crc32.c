/* IEEE 802.3 CRC-32: bit-by-bit reference and runtime-generated 256-entry table. */
#include "runtime.h"

#define CRC32_POLY 0xedb88320u

static uint32_t g_crc_table[256];

static VB_NOINLINE void crc32_init_table(uint32_t *table) {
    for (uint32_t i = 0; i < 256u; i++) {
        uint32_t c = i;
        for (int b = 0; b < 8; b++) {
            c = (c & 1u) ? (CRC32_POLY ^ (c >> 1)) : (c >> 1);
        }
        table[i] = c;
    }
}

static VB_NOINLINE uint32_t crc32_bit(const uint8_t *data, size_t len) {
    uint32_t crc = 0xffffffffu;
    for (size_t i = 0; i < len; i++) {
        crc ^= data[i];
        for (int b = 0; b < 8; b++) {
            crc = (crc & 1u) ? (CRC32_POLY ^ (crc >> 1)) : (crc >> 1);
        }
    }
    return ~crc;
}

static VB_NOINLINE uint32_t crc32_table(const uint8_t *data, size_t len) {
    uint32_t crc = 0xffffffffu;
    for (size_t i = 0; i < len; i++) {
        crc = g_crc_table[(crc ^ data[i]) & 0xffu] ^ (crc >> 8);
    }
    return ~crc;
}

int main(void) {
    static const uint8_t vec[] = {'1', '2', '3', '4', '5', '6', '7', '8', '9'};
    static const size_t lens[] = {0, 1, 2, 3, 4, 7, 15, 16, 64, 257};
    uint8_t buf[257];
    uint32_t rng = vb_u32(0x13572468u);

    crc32_init_table(g_crc_table);

    /* Standard check value for "123456789" is cbf43926. */
    uint32_t cb = crc32_bit(vec, sizeof vec);
    uint32_t ct = crc32_table(vec, sizeof vec);
    vb_hex32_nl(cb);
    vb_hex32_nl((cb == ct) ? 1u : 0u);

    for (size_t i = 0; i < sizeof buf; i++) {
        buf[i] = (uint8_t)vb_rng_next(&rng);
    }

    uint32_t h = 0u;
    for (size_t i = 0; i < VB_ARRAY_LEN(lens); i++) {
        size_t n = vb_u32((uint32_t)lens[i]);
        uint32_t r1 = crc32_bit(buf, n);
        uint32_t r2 = crc32_table(buf, n);
        vb_hash_u32(&h, r1);
        vb_hash_u32(&h, (r1 == r2) ? 1u : 0u);
    }
    vb_hex32_nl(h);

    return 0;
}
