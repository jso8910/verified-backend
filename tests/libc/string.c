/* What tests/c/runtime.c does not have. */
#include <stdint.h>
#include <string.h>

size_t strlen(const char *s) {
    const char *end = s;
    while (*end != '\0') {
        end++;
    }
    return (size_t)(end - s);
}

char *strchr(const char *s, int c) {
    for (;; s++) {
        if (*s == (char)c) {
            return (char *)s;
        }
        if (*s == '\0') {
            return NULL;
        }
    }
}

char *strrchr(const char *s, int c) {
    for (const char *end = s + strlen(s);; end--) {
        if (*end == (char)c) {
            return (char *)end;
        }
        if (end == s) {
            return NULL;
        }
    }
}

void *memchr(const void *s, int c, size_t n) {
    for (const uint8_t *byte = s; n > 0; byte++, n--) {
        if (*byte == (uint8_t)c) {
            return (void *)byte;
        }
    }
    return NULL;
}

size_t strspn(const char *s, const char *accepted) {
    size_t length = 0;
    while (s[length] != '\0' && strchr(accepted, s[length]) != NULL) {
        length++;
    }
    return length;
}

size_t strcspn(const char *s, const char *refused) {
    size_t length = 0;
    while (s[length] != '\0' && strchr(refused, s[length]) == NULL) {
        length++;
    }
    return length;
}

int strncmp(const char *a, const char *b, size_t n) {
    for (; n > 0; a++, b++, n--) {
        if (*a != *b || *a == '\0') {
            return (uint8_t)*a - (uint8_t)*b;
        }
    }
    return 0;
}

int strcmp(const char *a, const char *b) {
    return strncmp(a, b, SIZE_MAX);
}

char *stpcpy(char *dst, const char *src) {
    while ((*dst = *src++) != '\0') {
        dst++;
    }
    return dst;
}

char *strcpy(char *dst, const char *src) {
    stpcpy(dst, src);
    return dst;
}

char *strncpy(char *dst, const char *src, size_t n) {
    for (size_t i = 0; i < n; i++) {
        dst[i] = *src;
        if (*src != '\0') {
            src++;
        }
    }
    return dst;
}
