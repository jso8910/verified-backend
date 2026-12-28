// Source of program.elf, which scripts/sim-fixture.sh builds. It uses writable
// and zeroed data, constants, stack arguments, saved registers, a jump table
// or branches, recursion, and byte, halfword and word accesses.
extern volatile unsigned char vb_output;
extern volatile unsigned vb_exit;

struct item {
  signed char byte;
  unsigned short half;
  unsigned word;
};

static const char digits[] = "0123456789abcdef";
static struct item items[] = {{-1, 65535, 7}, {100, 2, 1u << 31}};
static unsigned total;

static void print(const char *text) {
  while (*text)
    vb_output = *text++;
}

static void print_hex(unsigned value) {
  for (int shift = 28; shift >= 0; shift -= 4)
    vb_output = digits[value >> shift & 15];
  vb_output = '\n';
}

__attribute__((noinline)) unsigned factorial(unsigned n) {
  return n < 2 ? 1 : n * factorial(n - 1);
}

__attribute__((noinline)) int ten(int a, int b, int c, int d, int e, int f,
                                  int g, int h, int i, int j) {
  return a - b + c - d + e - f + g - h + i * j;
}

__attribute__((noinline)) unsigned mix(unsigned a, unsigned b) {
  return (a ^ b) / 3 + (a % (b | 1));
}

int main(void) {
  print("hello\n");
  for (unsigned i = 0; i < 2; i++) {
    items[i].half += 1;
    total += items[i].byte + items[i].half + items[i].word;
  }
  print_hex(total);
  print_hex(factorial(10));
  print_hex(ten(1, 2, 3, 4, 5, 6, 7, 8, 9, 10));
  print_hex(mix(0xdeadbeef, 1000));
  vb_exit = 42;
  return 0;
}
