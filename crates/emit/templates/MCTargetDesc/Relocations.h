// The ABI's relocations as data, and how to apply them. The assembler and LLD
// both use this, so they cannot disagree. LLD does not link this target's
// libraries, so everything is inline.

#ifndef LLVM_LIB_TARGET_@ID@_MCTARGETDESC_RELOCATIONS_H
#define LLVM_LIB_TARGET_@ID@_MCTARGETDESC_RELOCATIONS_H

#include "Bytes.h"
#include "llvm/ADT/ArrayRef.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/Support/MathExtras.h"
#include <algorithm>
#include <cstdint>
#include <optional>

namespace llvm::@ID@ {

/// Width bits of the value, from bit ValueLow, go to the bits from FieldLow.
struct RelocationBits {
  uint8_t ValueLow;
  uint8_t FieldLow;
  uint8_t Width;
};

/// Edits one word of Size bytes.
struct RelocationPatch {
  /// In bytes from the relocated place.
  uint32_t Offset;
  uint8_t Size;
  /// Added to the value first.
  int64_t Rounding;
  ArrayRef<RelocationBits> Bits;
};

struct RelocationInfo {
  /// How to calculate the value from the symbol S, addend A and place P.
  enum FormulaTy : uint8_t {
    /// S + A
    Absolute,
    /// S + A - P
    PCRelative,
    /// The value of the relocation at the address S. Only the linker knows it.
    SameAsHighPart,
  };

  enum ResultTy { Applied, OutOfRange, Misaligned };

  const char *Name;
  /// The ELF number.
  uint8_t Type;
  FormulaTy Formula;
  endianness Order;
  /// If it fills a whole word of plain data in the byte order of data, the size
  /// of that word. Otherwise 0.
  uint8_t DataSize;
  /// The smallest and largest value. Any 32-bit number, signed or unsigned,
  /// lies between them if the ABI has no limit.
  int64_t Min;
  int64_t Max;
  /// The value must be a multiple of this.
  uint32_t Alignment;
  ArrayRef<RelocationPatch> Patches;

  /// Bytes from the place that it may change.
  unsigned size() const {
    unsigned Size = 0;
    for (const RelocationPatch &Patch : Patches)
      Size = std::max(Size, Patch.Offset + Patch.Size);
    return Size;
  }

  /// Whether it leaves out low bits of the value, which another relocation must
  /// then store.
  bool isHighPart() const {
    unsigned Lowest = 32;
    for (const RelocationPatch &Patch : Patches)
      for (const RelocationBits &Bits : Patch.Bits)
        Lowest = std::min<unsigned>(Lowest, Bits.ValueLow);
    return uint64_t(1) << Lowest > Alignment;
  }

  /// Stores a value. Changes nothing if the value does not fit.
  ResultTy apply(int64_t Value, uint8_t *Place) const {
    std::optional<int64_t> InRange = valueInRange(Value);
    if (!InRange)
      return OutOfRange;
    if (*InRange & (Alignment - 1))
      return Misaligned;
    for (const RelocationPatch &Patch : Patches) {
      uint64_t Rounded = uint64_t(*InRange) + uint64_t(Patch.Rounding);
      uint8_t *Bytes = Place + Patch.Offset;
      uint64_t Word = readBytes(Bytes, Patch.Size, Order);
      for (const RelocationBits &Bits : Patch.Bits) {
        uint64_t Mask = maskTrailingOnes<uint64_t>(Bits.Width);
        Word &= ~(Mask << Bits.FieldLow);
        Word |= (Rounded >> Bits.ValueLow & Mask) << Bits.FieldLow;
      }
      writeBytes(Bytes, Patch.Size, Order, Word);
    }
    return Applied;
  }

  /// Reads an addend that apply() stored. Bits that the place does not hold
  /// come back as zeros, or as copies of the sign.
  int64_t readAddend(const uint8_t *Place) const {
    uint64_t Addend = 0;
    unsigned Width = 1;
    for (const RelocationPatch &Patch : Patches) {
      uint64_t Word = readBytes(Place + Patch.Offset, Patch.Size, Order);
      for (const RelocationBits &Bits : Patch.Bits) {
        uint64_t Mask = maskTrailingOnes<uint64_t>(Bits.Width);
        Addend |= (Word >> Bits.FieldLow & Mask) << Bits.ValueLow;
        Width = std::max(Width, unsigned(Bits.ValueLow + Bits.Width));
      }
    }
    return Min < 0 ? SignExtend64(Addend, Width) : int64_t(Addend);
  }

private:
  /// Addresses wrap around after 32 bits, so 0xffffffff and -1 are the same
  /// value. Returns the one that is in range.
  std::optional<int64_t> valueInRange(int64_t Value) const {
    if (!isInt<32>(Value) && !isUInt<32>(Value))
      return std::nullopt;
    for (int64_t Same : {int64_t(int32_t(Value)), int64_t(uint32_t(Value))})
      if (Min <= Same && Same <= Max)
        return Same;
    return std::nullopt;
  }
};

namespace relocations {
#include "Relocations.inc"
} // namespace relocations

/// Whether relocation records hold the addend. If not, the relocated bits do.
constexpr bool HasAddends = @HAS_ADDENDS@;

/// `e_flags` of every object and linked file.
constexpr uint32_t EFlags = @E_FLAGS@;

/// The relocation with this ELF number, or null.
static inline const RelocationInfo *relocationInfo(unsigned Type) {
  ArrayRef<RelocationInfo> Table = relocations::Table;
  const auto *Found = find_if(
      Table, [&](const RelocationInfo &Info) { return Info.Type == Type; });
  return Found == Table.end() ? nullptr : Found;
}

} // namespace llvm::@ID@

#endif
