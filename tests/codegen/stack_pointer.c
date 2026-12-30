// Copies of the stack pointer that last longer than a few instructions. Each
// array of variable length saves the stack pointer and restores it afterwards.

unsigned few(unsigned n, unsigned seed) {
  for (unsigned i = 0; i < n; i++) {
    volatile unsigned array[i + 1];
    array[i] = seed + i;
    array[0] ^= 3;
    seed = (array[i] << 1) ^ i;
  }
  return seed;
}

// So many values at once that LLVM uses every register it can.
unsigned many(unsigned n, unsigned seed) {
  volatile unsigned start = seed;
  unsigned a = start, b = start + 1, c = start + 2, d = start + 3;
  unsigned e = start + 4, f = start + 5, g = start + 6, h = start + 7;
  for (unsigned i = 0; i < n; i++) {
    volatile unsigned array[i + 1];
    array[i] = a + i;
    a += b ^ array[i];
    b += c ^ i;
    c += d ^ a;
    d += e ^ i;
    e += f ^ c;
    f += g ^ i;
    g += h ^ e;
    h += array[i];
  }
  return a ^ b ^ c ^ d ^ e ^ f ^ g ^ h;
}

__attribute__((noinline)) unsigned last(volatile unsigned *array, unsigned n) {
  return array[n - 1];
}

// Locals next to memory that stays until the function returns, so only the frame
// pointer can reach them.
unsigned frame(unsigned n, unsigned seed) {
  volatile unsigned fixed[40];
  fixed[0] = fixed[39] = seed;
  for (unsigned i = 0; i < n; i++) {
    volatile unsigned *more = __builtin_alloca(4 * (i + 1));
    more[i] = fixed[39] + i;
    volatile unsigned array[i + 2];
    array[i + 1] = more[i] ^ 5;
    fixed[39] = last(array, i + 2) + last(more, i + 1);
  }
  return fixed[39] ^ fixed[0];
}
