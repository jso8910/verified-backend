/* What lwIP must know about the compiler and the machine. */
#ifndef VB_LWIP_CC_H
#define VB_LWIP_CC_H

#include <stdlib.h>

#ifndef BYTE_ORDER
#define LITTLE_ENDIAN __ORDER_LITTLE_ENDIAN__
#define BIG_ENDIAN __ORDER_BIG_ENDIAN__
#define BYTE_ORDER __BYTE_ORDER__
#endif

/* The small C library does not have these headers. */
#define LWIP_NO_UNISTD_H 1
#define LWIP_NO_CTYPE_H 1

/* The same numbers in each run, for the first number of a connection. */
unsigned int next_random(void);
#define LWIP_RAND() next_random()

#define LWIP_PLATFORM_DIAG(message) ((void)0)
#define LWIP_PLATFORM_ASSERT(message) abort()

#endif
