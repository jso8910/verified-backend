/* Reads the settings of a thermostat, as JSON, with jsmn. It finds values by their
   keys and converts them, like a program that gets such a message from a network. */
#include "../c/runtime.h"

#define JSMN_STATIC
#define JSMN_STRICT
#include <jsmn.h>
#include <string.h>

#define REPEATS 16
#define MOST_TOKENS 160

static char message[] =
    "{\n"
    "  \"device\": \"thermostat-0042\",\n"
    "  \"version\": 7,\n"
    "  \"owner\": {\"name\": \"J. M\\u00fcller\", \"language\": \"de\", \"admin\": false},\n"
    "  \"location\": {\"building\": \"B\", \"floor\": 3, \"room\": \"3.14 \\\"Lab\\\"\"},\n"
    "  \"network\": {\n"
    "    \"dhcp\": true, \"address\": null, \"dns\": [\"192.0.2.1\", \"198.51.100.7\"],\n"
    "    \"server\": \"sensors.example.org\", \"port\": 8883, \"keepalive\": 120\n"
    "  },\n"
    "  \"limits\": {\"low\": -40, \"high\": 85, \"step\": 5, \"alarm\": 60},\n"
    "  \"schedule\": [\n"
    "    {\"day\": 1, \"from\": 360, \"to\": 540, \"target\": 21},\n"
    "    {\"day\": 1, \"from\": 990, \"to\": 1350, \"target\": 22},\n"
    "    {\"day\": 2, \"from\": 360, \"to\": 540, \"target\": 21},\n"
    "    {\"day\": 2, \"from\": 990, \"to\": 1350, \"target\": 22},\n"
    "    {\"day\": 6, \"from\": 480, \"to\": 1380, \"target\": 23},\n"
    "    {\"day\": 7, \"from\": 480, \"to\": 1320, \"target\": 20}\n"
    "  ],\n"
    "  \"sensors\": [\n"
    "    {\"id\": 1, \"type\": \"temperature\", \"offset\": -3, \"history\": [201, 203, 207, 210]},\n"
    "    {\"id\": 2, \"type\": \"humidity\", \"offset\": 0, \"history\": [45, 44, 47, 51]},\n"
    "    {\"id\": 3, \"type\": \"pressure\", \"offset\": 12, \"history\": [1013, 1012, 998, 1002]}\n"
    "  ]\n"
    "}\n";

static jsmntok_t tokens[MOST_TOKENS];
static uint32_t hash = 1;

static bool is_text(const jsmntok_t *token, const char *text) {
    size_t length = (size_t)(token->end - token->start);
    return token->type == JSMN_STRING && strlen(text) == length &&
           strncmp(message + token->start, text, length) == 0;
}

/* The token after a value and everything in it. */
static int after(int token) {
    int end = tokens[token].end, count = 0;
    do {
        count++;
    } while (token + count < MOST_TOKENS && tokens[token + count].start < end &&
             tokens[token + count].end > 0);
    return token + count;
}

/* The value of a key in an object, or -1. */
static int find(int object, const char *key) {
    int token = object + 1;
    for (int i = 0; i < tokens[object].size; i++) {
        if (is_text(&tokens[token], key)) {
            return token + 1;
        }
        token = after(token + 1);
    }
    return -1;
}

static int32_t number(int token) {
    const char *c = message + tokens[token].start;
    bool is_negative = *c == '-';
    int32_t value = 0;
    for (c += is_negative; c < message + tokens[token].end; c++) {
        value = value * 10 + (*c - '0');
    }
    return is_negative ? -value : value;
}

static void read_settings(void) {
    static const char *const limits[] = {"low", "high", "step", "alarm"};
    int object = find(0, "limits");
    for (size_t i = 0; i < VB_ARRAY_LEN(limits); i++) {
        vb_hash_u32(&hash, (uint32_t)number(find(object, limits[i])));
    }
    vb_hash_u32(&hash, (uint32_t)number(find(find(0, "network"), "port")));

    int schedule = find(0, "schedule"), minutes = 0;
    for (int i = 0, entry = schedule + 1; i < tokens[schedule].size; i++) {
        minutes += number(find(entry, "to")) - number(find(entry, "from"));
        entry = after(entry);
    }
    vb_hash_u32(&hash, (uint32_t)minutes);

    int sensors = find(0, "sensors");
    for (int i = 0, sensor = sensors + 1; i < tokens[sensors].size; i++) {
        int history = find(sensor, "history");
        int32_t sum = number(find(sensor, "offset")) * tokens[history].size;
        for (int j = 1; j <= tokens[history].size; j++) {
            sum += number(history + j);
        }
        vb_hash_u32(&hash, (uint32_t)sum);
        sensor = after(sensor);
    }
}

/* The number of tokens, or an error. */
static int parse(size_t length) {
    jsmn_parser parser;
    memset(tokens, 0, sizeof tokens);
    jsmn_init(&parser);
    return jsmn_parse(&parser, message, length, tokens, MOST_TOKENS);
}

int main(void) {
    size_t length = strlen(vb_ptr(message));
    char *version = strchr(message, '7');
    for (int i = 0; i < REPEATS; i++) {
        /* Another message each time. */
        *version = (char)('0' + (i & 7));
        int count = parse(length);
        if (count < 1) {
            return 1;
        }
        for (int j = 0; j < count; j++) {
            vb_hash_u32(&hash, (uint32_t)tokens[j].type << 28 |
                                   (uint32_t)tokens[j].start << 16 |
                                   (uint32_t)(tokens[j].end << 4 | (tokens[j].size & 15)));
        }
        read_settings();
        /* Only the first part has arrived. */
        if (parse(length / 2 + (size_t)(i & 15)) != JSMN_ERROR_PART) {
            return 2;
        }
    }
    vb_hex32_nl(hash);
    return 0;
}
