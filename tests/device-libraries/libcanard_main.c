/* Two devices on a CAN bus, with libcanard: one sends measurements and asks for
   settings, the other one answers. */
#include "../c/runtime.h"

#include <canard.h>
#include <stdlib.h>

#define REPEATS 62
#define MEASUREMENT 1234
#define LONG_REPORT 40000
#define SETTINGS 77
#define SENSOR_ID 11
#define SERVER_ID 42

/* Blocks of one size for everything, so that nothing depends on the addresses. */
#define BLOCK_SIZE 512
#define BLOCKS 128

typedef union block {
    union block *next;
    uint64_t alignment;
    uint8_t bytes[BLOCK_SIZE];
} block;

static block blocks[BLOCKS];
static block *unused;
static uint32_t used;

static void check(bool condition) {
    if (!condition) {
        vb_puts("wrong\n");
        abort();
    }
}

static void *take(canard_mem_t memory, size_t size) {
    (void)memory;
    check(size <= BLOCK_SIZE && unused != NULL);
    block *taken = unused;
    unused = taken->next;
    used++;
    return taken;
}

static void give_back(canard_mem_t memory, size_t size, void *data) {
    (void)memory, (void)size;
    if (data != NULL) {
        block *returned = data;
        returned->next = unused;
        unused = returned;
        used--;
    }
}

static const canard_mem_vtable_t memory_functions = {.free = give_back, .alloc = take};
static const canard_mem_t memory = {.vtable = &memory_functions};

/* A frame on the bus. */
typedef struct {
    uint32_t id;
    uint8_t size;
    uint8_t bytes[CANARD_MTU_CAN_FD];
    const canard_t *sender;
} frame;

#define BUS_SIZE 8

static frame bus[BUS_SIZE];
static size_t on_bus;
static canard_us_t microseconds;
static uint32_t hash = 1, frames, answers, measurements;
static canard_t sensor, server;

static canard_us_t now(const canard_t *self) {
    (void)self;
    return microseconds;
}

static bool send_frame(canard_t *self, void *context, canard_us_t deadline, uint_least8_t interface,
                       bool fd, uint32_t id, canard_bytes_t data) {
    (void)context, (void)deadline, (void)interface, (void)fd;
    if (on_bus == BUS_SIZE) {
        return false; /* It tries again later. */
    }
    frame *next = &bus[on_bus++];
    next->id = id;
    next->size = (uint8_t)data.size;
    next->sender = self;
    if (data.size > 0) {
        memcpy(next->bytes, data.data, data.size);
    }
    return true;
}

static const canard_vtable_t functions = {.now = now, .tx = send_frame};

static void hash_payload(canard_payload_t payload) {
    const uint8_t *bytes = payload.view.data;
    vb_hash_u32(&hash, (uint32_t)payload.view.size);
    for (size_t i = 0; i < payload.view.size; i++) {
        vb_hash_u32(&hash, bytes[i]);
    }
    give_back(memory, payload.origin.size, payload.origin.data);
}

static void receive_measurement(canard_subscription_t *self, canard_us_t time,
                                canard_prio_t priority, uint_least8_t source, uint_least8_t number,
                                canard_payload_t payload) {
    (void)time;
    check(source == SENSOR_ID);
    vb_hash_u32(&hash, (uint32_t)self->port_id << 16 | (uint32_t)priority << 8 | number);
    hash_payload(payload);
    measurements++;
}

/* The answer to a request goes out after the frame that completed it. */
static bool has_request;
static uint_least8_t request_number;
static uint8_t requested;

static void receive_request(canard_subscription_t *self, canard_us_t time, canard_prio_t priority,
                            uint_least8_t source, uint_least8_t number, canard_payload_t payload) {
    (void)self, (void)time, (void)priority;
    check(source == SENSOR_ID && payload.view.size >= 1);
    requested = *(const uint8_t *)payload.view.data;
    request_number = number;
    has_request = true;
    hash_payload(payload);
}

static void receive_answer(canard_subscription_t *self, canard_us_t time, canard_prio_t priority,
                           uint_least8_t source, uint_least8_t number, canard_payload_t payload) {
    (void)self, (void)time, (void)priority, (void)number;
    check(source == SERVER_ID);
    hash_payload(payload);
    answers++;
}

static const canard_subscription_vtable_t for_measurements = {receive_measurement};
static const canard_subscription_vtable_t for_requests = {receive_request};
static const canard_subscription_vtable_t for_answers = {receive_answer};

static canard_bytes_chain_t chain(const void *data, size_t size) {
    return (canard_bytes_chain_t){.bytes = {.size = size, .data = data}};
}

/* Each frame reaches the other device. */
static void deliver(void) {
    while (on_bus > 0) {
        size_t count = on_bus;
        for (size_t i = 0; i < count; i++) {
            canard_t *receiver = bus[i].sender == &sensor ? &server : &sensor;
            canard_bytes_t data = {.size = bus[i].size, .data = bus[i].bytes};
            check(canard_ingest_frame(receiver, microseconds, 0, bus[i].id, data));
            vb_hash_u32(&hash, bus[i].id);
            frames++;
            microseconds += 100;
        }
        on_bus = 0;
        canard_poll(&sensor, 1);
        canard_poll(&server, 1);
    }
}

static void start(canard_t *device, uint8_t id, bool fd) {
    canard_mem_set_t all = {memory, memory, memory, memory, memory};
    check(canard_new(device, &functions, all, 1, 64, id * 1000003u, 0));
    check(canard_set_node_id(device, id));
    device->tx.fd = fd;
}

int main(void) {
    static canard_subscription_t subscriptions[4];
    for (size_t i = 0; i < BLOCKS; i++) {
        blocks[i].next = unused;
        unused = &blocks[i];
    }
    start(&sensor, SENSOR_ID, false);
    start(&server, SERVER_ID, true);
    const canard_us_t timeout = CANARD_DEFAULT_TRANSFER_ID_TIMEOUT_us;
    check(canard_subscribe_13b(&server, &subscriptions[0], MEASUREMENT, 64, timeout,
                               &for_measurements));
    check(canard_subscribe_16b(&server, &subscriptions[1], LONG_REPORT, 256, timeout,
                               &for_measurements));
    check(canard_subscribe_request(&server, &subscriptions[2], SETTINGS, 16, timeout,
                                   &for_requests));
    check(canard_subscribe_response(&sensor, &subscriptions[3], SETTINGS, 256, &for_answers));

    uint32_t random = vb_u32(521288629u);
    uint8_t report[180], settings[130];
    for (uint32_t i = 0; i < REPEATS; i++) {
        uint_least8_t number = (uint_least8_t)(i & CANARD_TRANSFER_ID_MAX);
        canard_us_t deadline = microseconds + 1000000;
        for (size_t j = 0; j < sizeof report; j++) {
            report[j] = (uint8_t)(vb_rng_next(&random) >> 8);
        }
        /* A short message, a long one of many frames, and a request. The long one has
           the lowest priority. */
        size_t size = 100 + (i * 13) % 80;
        check(canard_publish_16b(&sensor, deadline, 1, canard_prio_low, LONG_REPORT, number,
                                 chain(report, size), NULL));
        check(canard_publish_13b(&sensor, deadline, 1, canard_prio_high, MEASUREMENT, number,
                                 chain(report + 3, 6), NULL));
        check(canard_request(&sensor, deadline, canard_prio_nominal, SETTINGS, SERVER_ID, number,
                             chain(report + 9, 1), NULL));
        canard_poll(&sensor, 1);
        deliver();
        check(has_request);
        has_request = false;
        for (size_t j = 0; j < sizeof settings; j++) {
            settings[j] = (uint8_t)(requested + j);
        }
        check(canard_respond(&server, microseconds + 1000000, canard_prio_nominal, SETTINGS,
                             SENSOR_ID, request_number, chain(settings, sizeof settings), NULL));
        canard_poll(&server, 1);
        deliver();
        check(answers == i + 1 && measurements == 2 * (i + 1));
        microseconds += 50000;
    }
    check(server.err.rx_frame == 0 && server.err.rx_transfer == 0 && sensor.err.rx_frame == 0);
    canard_unsubscribe(&sensor, &subscriptions[3]);
    for (size_t i = 0; i < 3; i++) {
        canard_unsubscribe(&server, &subscriptions[i]);
    }
    canard_destroy(&sensor);
    canard_destroy(&server);
    /* Everything was given back. */
    check(used == 0);
    vb_hash_u32(&hash, frames);
    vb_hex32_nl(hash);
    return 0;
}
