#ifndef VB_STDIO_H
#define VB_STDIO_H
#include <stdarg.h>
#include <stddef.h>

#define EOF (-1)
typedef struct vb_file FILE;
extern FILE *stdout, *stderr;

int printf(const char *format, ...);
int fprintf(FILE *file, const char *format, ...);
int sprintf(char *buffer, const char *format, ...);
int snprintf(char *buffer, size_t size, const char *format, ...);
int vprintf(const char *format, va_list arguments);
int vfprintf(FILE *file, const char *format, va_list arguments);
int vsprintf(char *buffer, const char *format, va_list arguments);
int vsnprintf(char *buffer, size_t size, const char *format, va_list arguments);
int puts(const char *s);
int putchar(int c);
int putc(int c, FILE *file);
int fputc(int c, FILE *file);
int fputs(const char *s, FILE *file);
int fflush(FILE *file);
size_t fwrite(const void *data, size_t size, size_t count, FILE *file);
#endif
