/* A device that sends measurements with UDP, and has a small web server, with lwIP. It
   talks to itself: all packets go through the whole network code, and then back. */
#include "../c/runtime.h"

#include <lwip/init.h>
#include <lwip/netif.h>
#include <lwip/tcp.h>
#include <lwip/timeouts.h>
#include <lwip/udp.h>

#define REPEATS 40
#define MEASUREMENTS_PORT 5683
#define WEB_PORT 80
#define PAGE_SIZE 3000

static uint32_t hash = 1, milliseconds, random_state = 2463534242u;

unsigned int next_random(void) {
    return vb_rng_next(&random_state);
}

/* lwIP asks for the time. */
u32_t sys_now(void) {
    return milliseconds;
}

static void check(bool condition) {
    if (!condition) {
        vb_puts("wrong\n");
        abort();
    }
}

static void hash_bytes(const struct pbuf *p) {
    for (; p != NULL; p = p->next) {
        const uint8_t *bytes = p->payload;
        for (size_t i = 0; i < p->len; i++) {
            vb_hash_u32(&hash, bytes[i]);
        }
    }
}

/* What a sensor sends, with the highest byte of a number first. */
typedef struct {
    u32_t time;
    u16_t sensor;
    s16_t value;
} measurement;

static uint32_t received_measurements, answers;

/* The server for measurements answers with their number. */
static void receive_measurements(void *argument, struct udp_pcb *pcb, struct pbuf *p,
                                 const ip_addr_t *address, u16_t port) {
    (void)argument;
    measurement m;
    for (u16_t at = 0; pbuf_copy_partial(p, &m, sizeof m, at) == sizeof m; at += sizeof m) {
        vb_hash_u32(&hash, lwip_ntohl(m.time));
        vb_hash_u32(&hash, (uint32_t)lwip_ntohs(m.sensor) << 16 | lwip_ntohs((u16_t)m.value));
        received_measurements++;
    }
    pbuf_free(p);
    p = pbuf_alloc(PBUF_TRANSPORT, sizeof(u32_t), PBUF_RAM);
    check(p != NULL);
    u32_t count = lwip_htonl(received_measurements);
    check(pbuf_take(p, &count, sizeof count) == ERR_OK);
    check(udp_sendto(pcb, p, address, port) == ERR_OK);
    pbuf_free(p);
}

static void receive_answer(void *argument, struct udp_pcb *pcb, struct pbuf *p,
                           const ip_addr_t *address, u16_t port) {
    (void)argument, (void)pcb, (void)address, (void)port;
    hash_bytes(p);
    pbuf_free(p);
    answers++;
}

static void send_measurements(struct udp_pcb *sensor, uint32_t round) {
    measurement m[12];
    for (size_t i = 0; i < VB_ARRAY_LEN(m); i++) {
        m[i].time = lwip_htonl(1767052800u + 60 * round + (uint32_t)i);
        m[i].sensor = lwip_htons((u16_t)(100 + i));
        m[i].value = (s16_t)lwip_htons((u16_t)(vb_rng_next(&random_state) & 0x3ff) - 200);
    }
    struct pbuf *p = pbuf_alloc(PBUF_TRANSPORT, sizeof m, PBUF_RAM);
    check(p != NULL && pbuf_take(p, m, sizeof m) == ERR_OK);
    check(udp_send(sensor, p) == ERR_OK);
    pbuf_free(p);
}

/* What the web server sends. */
static char page[PAGE_SIZE];

typedef struct {
    size_t sent, confirmed;
} transfer;

static transfer transfers[4];

static void send_more(struct tcp_pcb *pcb, transfer *t) {
    while (t->sent < PAGE_SIZE && tcp_sndbuf(pcb) > 0) {
        size_t size = LWIP_MIN(PAGE_SIZE - t->sent, 700);
        size = LWIP_MIN(size, tcp_sndbuf(pcb));
        if (tcp_write(pcb, page + t->sent, (u16_t)size, TCP_WRITE_FLAG_COPY) != ERR_OK) {
            break; /* The queue is full. The rest follows later. */
        }
        t->sent += size;
    }
    check(tcp_output(pcb) == ERR_OK);
}

static err_t page_was_sent(void *argument, struct tcp_pcb *pcb, u16_t size) {
    transfer *t = argument;
    t->confirmed += size;
    if (t->confirmed == PAGE_SIZE) {
        tcp_arg(pcb, NULL);
        return tcp_close(pcb);
    }
    send_more(pcb, t);
    return ERR_OK;
}

static err_t receive_request(void *argument, struct tcp_pcb *pcb, struct pbuf *p, err_t error) {
    check(error == ERR_OK);
    if (p == NULL) {
        return ERR_OK;
    }
    hash_bytes(p);
    check(pbuf_memcmp(p, 0, "GET /", 5) == 0);
    tcp_recved(pcb, p->tot_len);
    pbuf_free(p);
    send_more(pcb, argument);
    return ERR_OK;
}

static err_t accept_connection(void *argument, struct tcp_pcb *pcb, err_t error) {
    static size_t connections;
    (void)argument;
    check(error == ERR_OK);
    transfer *t = &transfers[connections++ % VB_ARRAY_LEN(transfers)];
    *t = (transfer){0};
    tcp_arg(pcb, t);
    tcp_recv(pcb, receive_request);
    tcp_sent(pcb, page_was_sent);
    return ERR_OK;
}

static size_t page_received;
static bool page_is_complete;

static err_t receive_page(void *argument, struct tcp_pcb *pcb, struct pbuf *p, err_t error) {
    (void)argument;
    check(error == ERR_OK);
    if (p == NULL) {
        page_is_complete = true;
        return tcp_close(pcb);
    }
    check(pbuf_memcmp(p, 0, page + page_received, LWIP_MIN(p->tot_len, 32)) == 0);
    page_received += p->tot_len;
    hash_bytes(p);
    tcp_recved(pcb, p->tot_len);
    pbuf_free(p);
    return ERR_OK;
}

static err_t send_request(void *argument, struct tcp_pcb *pcb, err_t error) {
    static const char request[] = "GET /status HTTP/1.0\r\nHost: localhost\r\n\r\n";
    (void)argument;
    check(error == ERR_OK);
    check(tcp_write(pcb, request, sizeof request - 1, 0) == ERR_OK);
    return tcp_output(pcb);
}

static void lost_connection(void *argument, err_t error) {
    (void)argument, (void)error;
    check(false);
}

int main(void) {
    for (size_t i = 0; i < PAGE_SIZE; i++) {
        page[i] = "measured values "[i & 15];
        page[i] = (char)(page[i] ^ (i >> 8 & 3));
    }
    lwip_init();
    ip_addr_t self;
    IP_ADDR4(&self, 127, 0, 0, 1);

    struct udp_pcb *measurements = udp_new(), *sensor = udp_new();
    check(measurements != NULL && sensor != NULL);
    check(udp_bind(measurements, IP_ADDR_ANY, MEASUREMENTS_PORT) == ERR_OK);
    udp_recv(measurements, receive_measurements, NULL);
    check(udp_connect(sensor, &self, MEASUREMENTS_PORT) == ERR_OK);
    udp_recv(sensor, receive_answer, NULL);

    struct tcp_pcb *web = tcp_new();
    check(web != NULL && tcp_bind(web, IP_ADDR_ANY, WEB_PORT) == ERR_OK);
    web = tcp_listen(web);
    check(web != NULL);
    tcp_accept(web, accept_connection);

    for (uint32_t round = 0; round < REPEATS; round++) {
        send_measurements(sensor, round);
        page_received = 0;
        page_is_complete = false;
        struct tcp_pcb *browser = tcp_new();
        check(browser != NULL);
        tcp_recv(browser, receive_page);
        tcp_err(browser, lost_connection);
        check(tcp_connect(browser, &self, WEB_PORT, send_request) == ERR_OK);
        for (int i = 0; !page_is_complete || answers <= round; i++) {
            check(i < 1000);
            netif_poll_all();
            milliseconds += 10;
            sys_check_timeouts();
        }
        check(page_received == PAGE_SIZE);
    }
    vb_hash_u32(&hash, received_measurements);
    vb_hex32_nl(hash);
    return 0;
}
