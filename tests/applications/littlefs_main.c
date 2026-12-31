/* A small device with a file system, littlefs, on a disk in memory: it counts its
   starts, replaces its settings, writes a log and removes old ones. Only the contents of
   the files are compared: where littlefs puts them on the disk depends on the byte
   order of the machine, because of lfs->seed. */
#include "../c/runtime.h"

#include <lfs.h>
#include <stdlib.h>

#define REPEATS 6
#define BLOCK 512
#define BLOCKS 128
#define CACHE 64
#define KEPT_LOGS 4

static uint8_t disk[BLOCKS][BLOCK];

static int disk_read(const struct lfs_config *c, lfs_block_t block, lfs_off_t off,
                     void *buffer, lfs_size_t size) {
    (void)c;
    memcpy(buffer, &disk[block][off], size);
    return 0;
}

/* Like flash memory, this can only clear bits. */
static int disk_write(const struct lfs_config *c, lfs_block_t block, lfs_off_t off,
                      const void *buffer, lfs_size_t size) {
    (void)c;
    const uint8_t *bytes = buffer;
    for (lfs_size_t i = 0; i < size; i++) {
        disk[block][off + i] &= bytes[i];
    }
    return 0;
}

static int disk_erase(const struct lfs_config *c, lfs_block_t block) {
    (void)c;
    memset(disk[block], 0xff, BLOCK);
    return 0;
}

static int disk_sync(const struct lfs_config *c) {
    (void)c;
    return 0;
}

static uint8_t read_buffer[CACHE], write_buffer[CACHE], lookahead[16], file_buffer[CACHE];

static const struct lfs_config configuration = {
    .read = disk_read,
    .prog = disk_write,
    .erase = disk_erase,
    .sync = disk_sync,
    .read_size = 16,
    .prog_size = 16,
    .block_size = BLOCK,
    .block_count = BLOCKS,
    .block_cycles = 100,
    .cache_size = CACHE,
    .lookahead_size = sizeof lookahead,
    .read_buffer = read_buffer,
    .prog_buffer = write_buffer,
    .lookahead_buffer = lookahead,
};
static const struct lfs_file_config file_configuration = {.buffer = file_buffer};

static lfs_t fs;
static uint32_t hash = 1;

/* Ends the program if a function returns an error. */
static int right(int result) {
    if (result < 0) {
        vb_hex32_nl((uint32_t)-result);
        abort();
    }
    return result;
}

static void open(lfs_file_t *file, const char *path, int flags) {
    right(lfs_file_opencfg(&fs, file, path, flags, &file_configuration));
}

/* Numbers in files have the lowest byte first on every machine. */
static uint32_t count_start(void) {
    lfs_file_t file;
    uint8_t bytes[4] = {0};
    open(&file, "starts", LFS_O_RDWR | LFS_O_CREAT);
    right(lfs_file_read(&fs, &file, bytes, sizeof bytes));
    uint32_t count = bytes[0] | (uint32_t)bytes[1] << 8 | (uint32_t)bytes[2] << 16;
    count++;
    for (int i = 0; i < 4; i++) {
        bytes[i] = (uint8_t)(count >> 8 * i);
    }
    right(lfs_file_rewind(&fs, &file));
    right(lfs_file_write(&fs, &file, bytes, sizeof bytes));
    right(lfs_file_close(&fs, &file));
    return count;
}

/* The name of a log, such as "logs/007.txt". */
static void name_log(char *path, uint32_t number) {
    strcpy(path, "logs/000.txt");
    for (char *digit = path + 7; number > 0; digit--, number /= 10) {
        *digit = (char)('0' + number % 10);
    }
}

static void write_log(const char *path, uint32_t *random) {
    lfs_file_t file;
    open(&file, path, LFS_O_WRONLY | LFS_O_CREAT | LFS_O_APPEND);
    for (int i = 0; i < 24; i++) {
        char line[] = "temperature 00 humidity 00\n";
        uint32_t r = vb_rng_next(random);
        line[12] = (char)('0' + (r & 7));
        line[13] = (char)('0' + (r >> 3 & 7));
        line[24] = (char)('0' + (r >> 6 & 7));
        line[25] = (char)('0' + (r >> 9 & 7));
        right(lfs_file_write(&fs, &file, line, sizeof line - 1));
        if (i % 8 == 7) {
            right(lfs_file_sync(&fs, &file));
        }
    }
    right(lfs_file_close(&fs, &file));
}

/* Writes a new file first, so that a device that loses its power has the old settings
   or the new ones, but never a part. */
static void replace_settings(uint32_t start) {
    lfs_file_t file;
    uint8_t settings[90];
    for (size_t i = 0; i < sizeof settings; i++) {
        settings[i] = (uint8_t)(start * 5 + i);
    }
    open(&file, "settings.new", LFS_O_WRONLY | LFS_O_CREAT | LFS_O_TRUNC);
    right(lfs_file_write(&fs, &file, settings, sizeof settings));
    right(lfs_file_close(&fs, &file));
    right(lfs_rename(&fs, "settings.new", "settings"));
}

static void hash_file(const char *path) {
    lfs_file_t file;
    uint8_t bytes[50];
    int size;
    open(&file, path, LFS_O_RDONLY);
    while ((size = right(lfs_file_read(&fs, &file, bytes, sizeof bytes))) > 0) {
        for (int i = 0; i < size; i++) {
            vb_hash_u32(&hash, bytes[i]);
        }
    }
    right(lfs_file_close(&fs, &file));
}

static void hash_logs(void) {
    lfs_dir_t directory;
    struct lfs_info info;
    char path[32] = "logs/";
    right(lfs_dir_open(&fs, &directory, "logs"));
    while (right(lfs_dir_read(&fs, &directory, &info)) > 0) {
        if (info.type == LFS_TYPE_REG) {
            strcpy(path + 5, info.name);
            vb_hash_u32(&hash, info.size);
            hash_file(path);
        }
    }
    right(lfs_dir_close(&fs, &directory));
}

int main(void) {
    uint32_t random = vb_u32(123456789u);
    char path[32];
    right(lfs_format(&fs, &configuration));
    right(lfs_mount(&fs, &configuration));
    right(lfs_mkdir(&fs, "logs"));
    right(lfs_unmount(&fs));
    for (int i = 0; i < REPEATS; i++) {
        right(lfs_mount(&fs, &configuration));
        uint32_t start = count_start();
        name_log(path, start);
        write_log(path, &random);
        replace_settings(start);
        if (start > KEPT_LOGS) {
            name_log(path, start - KEPT_LOGS);
            right(lfs_remove(&fs, path));
        }
        hash_logs();
        hash_file("settings");
        vb_hash_u32(&hash, (uint32_t)right(lfs_fs_size(&fs)));
        right(lfs_unmount(&fs));
    }
    vb_hex32_nl(hash);
    return 0;
}
