#include <ctype.h>

int isdigit(int c) {
    return c >= '0' && c <= '9';
}

int isxdigit(int c) {
    int lower = tolower(c);
    return isdigit(c) || (lower >= 'a' && lower <= 'f');
}

int isspace(int c) {
    return c == ' ' || (c >= '\t' && c <= '\r');
}

int isprint(int c) {
    return c >= ' ' && c <= '~';
}

int tolower(int c) {
    return c >= 'A' && c <= 'Z' ? c - 'A' + 'a' : c;
}
