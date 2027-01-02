typedef unsigned char u8;
void swap_bytes(u8 *a, u8 *b, u8 *end) { do { u8 t = *a; *a++ = *b; *b++ = t; } while (b != end); }
