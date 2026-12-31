/* lwIP for a small device without an operating system: UDP and TCP over IPv4. */
#ifndef VB_LWIPOPTS_H
#define VB_LWIPOPTS_H

#define NO_SYS 1
#define SYS_LIGHTWEIGHT_PROT 0
#define LWIP_NETCONN 0
#define LWIP_SOCKET 0
#define LWIP_IPV6 0
#define LWIP_ARP 0
#define LWIP_ETHERNET 0

/* Packets go back to the device itself, from a queue. */
#define LWIP_NETIF_LOOPBACK 1
#define LWIP_HAVE_LOOPIF 1

#define MEM_ALIGNMENT __SIZEOF_POINTER__
#define MEM_SIZE 32768
#define MEMP_NUM_PBUF 32
#define MEMP_NUM_TCP_PCB 6
#define MEMP_NUM_TCP_SEG 32
#define PBUF_POOL_SIZE 32
#define TCP_MSS 536
#define TCP_WND (4 * TCP_MSS)
#define TCP_SND_BUF (4 * TCP_MSS)
#define LWIP_STATS 0

#endif
