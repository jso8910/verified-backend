/* Output only, because there is no file system. */
#include <ctype.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* In tests/c/runtime.c. */
void vb_putc(char c);

struct vb_file {
    /* Where the text goes, or the output of the program if there is none. */
    char *buffer;
    /* How much fits, with the zero at the end. */
    size_t size;
    /* How much was written, also if it did not fit. */
    size_t count;
};

static struct vb_file output;
FILE *stdout = &output, *stderr = &output;

int fputc(int c, FILE *file) {
    if (file->buffer == NULL) {
        vb_putc((char)c);
    } else if (file->count + 1 < file->size) {
        file->buffer[file->count] = (char)c;
    }
    file->count++;
    return (unsigned char)c;
}

int putc(int c, FILE *file) {
    return fputc(c, file);
}

int putchar(int c) {
    return fputc(c, stdout);
}

size_t fwrite(const void *data, size_t size, size_t count, FILE *file) {
    const char *bytes = data;
    for (size_t i = 0; i < size * count; i++) {
        fputc(bytes[i], file);
    }
    return count;
}

int fputs(const char *s, FILE *file) {
    fwrite(s, 1, strlen(s), file);
    return 0;
}

int puts(const char *s) {
    fputs(s, stdout);
    putchar('\n');
    return 0;
}

int fflush(FILE *file) {
    (void)file;
    return 0;
}

/* One conversion, such as `%-08.3lx`. */
struct format {
    bool left, zeros, plus, space, other_form;
    size_t width;
    /* Negative if there is none. */
    int precision;
};

static void repeat(char c, size_t count, FILE *file) {
    while (count-- > 0) {
        fputc(c, file);
    }
}

/* Writes a prefix such as a sign, zeros and digits, and fills up the width. */
static void field(const struct format *format, const char *prefix, size_t zeros,
                  const char *text, size_t length, FILE *file) {
    size_t all = strlen(prefix) + zeros + length;
    size_t fill = format->width > all ? format->width - all : 0;
    if (!format->left && !format->zeros) {
        repeat(' ', fill, file);
    }
    fputs(prefix, file);
    repeat('0', zeros + (format->zeros && !format->left ? fill : 0), file);
    fwrite(text, 1, length, file);
    if (format->left) {
        repeat(' ', fill, file);
    }
}

/* The digits of a number, which end at `end`. Returns where they start. */
static char *digits(uint64_t number, unsigned base, bool upper, char *end) {
    for (; number != 0; number /= base) {
        *--end = (upper ? "0123456789ABCDEF" : "0123456789abcdef")[number % base];
    }
    return end;
}

static const char *sign(const struct format *format, bool negative) {
    return negative ? "-" : format->plus ? "+" : format->space ? " " : "";
}

static void integer(struct format format, const char *prefix, uint64_t number,
                    unsigned base, bool upper, FILE *file) {
    char text[24];
    char *end = text + sizeof text;
    char *start = digits(number, base, upper, end);
    size_t length = (size_t)(end - start);
    size_t least = format.precision < 0 ? 1 : (size_t)format.precision;
    if (format.other_form && base == 8 && least <= length) {
        least = length + 1;
    }
    /* A precision turns off the flag 0. */
    format.zeros = format.zeros && format.precision < 0;
    field(&format, prefix, least > length ? least - length : 0, start, length, file);
}

/* `%f`, and `%g` for numbers that it writes without an exponent. Rounding can be
   wrong in the last digit. It aborts for numbers that are too large. */
static void floating(struct format format, double x, bool general, FILE *file) {
    bool negative = __builtin_signbit(x);
    double number = fabs(x);
    int places = format.precision < 0 ? 6 : format.precision;
    if (general) {
        /* The precision is the number of all digits. */
        places = places == 0 ? 0 : places - 1;
        if (number != 0 && !(number >= 1e-4 && number < 1e18)) {
            abort();
        }
        for (double limit = 10; number >= limit; limit *= 10) {
            places--;
        }
        for (double limit = 1; number != 0 && number < limit; limit /= 10) {
            places++;
        }
    }
    double scaled = number;
    for (int i = 0; i < places; i++) {
        scaled *= 10;
    }
    if (places < 0 || !(scaled < 1e18)) {
        abort();
    }
    uint64_t whole = (uint64_t)scaled;
    double rest = scaled - (double)whole;
    whole += rest > 0.5 || (rest == 0.5 && (whole & 1));
    while (general && places > 0 && whole % 10 == 0) {
        whole /= 10;
        places--;
    }
    char text[48];
    char *end = text + sizeof text, *start = end;
    if (places > 0) {
        for (int i = 0; i < places; i++) {
            *--start = (char)('0' + whole % 10);
            whole /= 10;
        }
        *--start = '.';
    }
    if (whole == 0) {
        *--start = '0';
    }
    start = digits(whole, 10, false, start);
    field(&format, sign(&format, negative), 0, start, (size_t)(end - start), file);
}

int vfprintf(FILE *file, const char *text, va_list arguments) {
    size_t before = file->count;
    for (; *text != '\0'; text++) {
        if (*text != '%') {
            fputc(*text, file);
            continue;
        }
        text++;
        struct format format = {.precision = -1};
        for (;; text++) {
            if (*text == '-') {
                format.left = true;
            } else if (*text == '0') {
                format.zeros = true;
            } else if (*text == '+') {
                format.plus = true;
            } else if (*text == ' ') {
                format.space = true;
            } else if (*text == '#') {
                format.other_form = true;
            } else {
                break;
            }
        }
        if (*text == '*') {
            int width = va_arg(arguments, int);
            format.left = format.left || width < 0;
            format.width = (size_t)abs(width);
            text++;
        }
        for (; isdigit(*text); text++) {
            format.width = 10 * format.width + (size_t)(*text - '0');
        }
        if (*text == '.') {
            text++;
            format.precision = 0;
            if (*text == '*') {
                format.precision = va_arg(arguments, int);
                text++;
            }
            for (; isdigit(*text); text++) {
                format.precision = 10 * format.precision + (*text - '0');
            }
        }
        /* The number of bytes. All other types have the size of an `int`. */
        size_t size = sizeof(int);
        for (;; text++) {
            if (*text == 'h') {
                size /= 2;
            } else if (*text == 'l') {
                size = size == sizeof(int) ? sizeof(long) : sizeof(long long);
                if (text[1] == 'l') {
                    text++;
                    size = sizeof(long long);
                }
            } else if (*text == 'j') {
                size = sizeof(intmax_t);
            } else if (*text != 'z' && *text != 't') {
                break;
            }
        }
        int unused = 64 - 8 * (int)size;
        unsigned base = 10;
        switch (*text) {
        case 'd':
        case 'i': {
            int64_t number = size > sizeof(int) ? va_arg(arguments, long long)
                                                : va_arg(arguments, int);
            number = (int64_t)((uint64_t)number << unused) >> unused;
            uint64_t size_only = number < 0 ? -(uint64_t)number : (uint64_t)number;
            integer(format, sign(&format, number < 0), size_only, 10, false, file);
            break;
        }
        case 'o':
            base = 8;
            goto without_sign;
        case 'x':
        case 'X':
            base = 16;
            goto without_sign;
        case 'u':
        without_sign: {
            uint64_t number = size > sizeof(int)
                                  ? va_arg(arguments, unsigned long long)
                                  : va_arg(arguments, unsigned);
            number = number << unused >> unused;
            bool upper = *text == 'X';
            const char *prefix = upper ? "0X" : "0x";
            bool has_prefix = format.other_form && base == 16 && number != 0;
            integer(format, has_prefix ? prefix : "", number, base, upper, file);
            break;
        }
        case 'p':
            integer(format, "0x", (uintptr_t)va_arg(arguments, void *), 16, false,
                    file);
            break;
        case 'c': {
            char c = (char)va_arg(arguments, int);
            field(&format, "", 0, &c, 1, file);
            break;
        }
        case 's': {
            const char *s = va_arg(arguments, const char *);
            size_t most = format.precision < 0 ? SIZE_MAX : (size_t)format.precision;
            size_t length = 0;
            while (length < most && s[length] != '\0') {
                length++;
            }
            field(&format, "", 0, s, length, file);
            break;
        }
        case 'f':
        case 'g':
            floating(format, va_arg(arguments, double), *text == 'g', file);
            break;
        case '%':
            fputc('%', file);
            break;
        default:
            /* Not supported. */
            abort();
        }
    }
    return (int)(file->count - before);
}

int vprintf(const char *format, va_list arguments) {
    return vfprintf(stdout, format, arguments);
}

int vsnprintf(char *buffer, size_t size, const char *format, va_list arguments) {
    char nothing;
    struct vb_file file = {.buffer = size == 0 ? &nothing : buffer, .size = size};
    int count = vfprintf(&file, format, arguments);
    if (size > 0) {
        buffer[file.count < size ? file.count : size - 1] = '\0';
    }
    return count;
}

int vsprintf(char *buffer, const char *format, va_list arguments) {
    return vsnprintf(buffer, SIZE_MAX, format, arguments);
}

/* Defines a function that passes its arguments on to the one with a list. */
#define VARIADIC(parameters, call)                                                 \
    parameters {                                                                   \
        va_list arguments;                                                         \
        va_start(arguments, format);                                               \
        int count = call;                                                          \
        va_end(arguments);                                                         \
        return count;                                                              \
    }

VARIADIC(int printf(const char *format, ...), vprintf(format, arguments))
VARIADIC(int fprintf(FILE *file, const char *format, ...),
         vfprintf(file, format, arguments))
VARIADIC(int sprintf(char *buffer, const char *format, ...),
         vsprintf(buffer, format, arguments))
VARIADIC(int snprintf(char *buffer, size_t size, const char *format, ...),
         vsnprintf(buffer, size, format, arguments))
