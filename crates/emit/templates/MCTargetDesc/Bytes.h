#ifndef LLVM_LIB_TARGET_@ID@_MCTARGETDESC_BYTES_H
#define LLVM_LIB_TARGET_@ID@_MCTARGETDESC_BYTES_H

#include "llvm/ADT/bit.h"
#include <cstdint>

namespace llvm::@ID@ {

/// Reads a number of Size bytes, which need not be a power of two.
inline uint64_t readBytes(const uint8_t *Bytes, unsigned Size,
                          endianness Order) {
  uint64_t Value = 0;
  for (unsigned I = 0; I != Size; ++I)
    Value = Value << 8 | Bytes[Order == endianness::big ? I : Size - 1 - I];
  return Value;
}

inline void writeBytes(uint8_t *Bytes, unsigned Size, endianness Order,
                       uint64_t Value) {
  for (unsigned I = 0; I != Size; ++I, Value >>= 8)
    Bytes[Order == endianness::little ? I : Size - 1 - I] = uint8_t(Value);
}

} // namespace llvm::@ID@

#endif
