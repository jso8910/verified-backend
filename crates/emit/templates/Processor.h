// What the instructions of the processor can do, for LLVM's passes that choose between
// programs which do the same. It comes from the ISA description and the ABI. A mistake
// here makes code slower, and not wrong. That holds only because isLegalAddressingMode in
// TargetLowering.cpp accepts every register alone as an address, without asking here.

#ifndef LLVM_LIB_TARGET_@ID@_PROCESSOR_H
#define LLVM_LIB_TARGET_@ID@_PROCESSOR_H

#include "llvm/ADT/ArrayRef.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/Support/MathExtras.h"
#include <cstdint>

namespace llvm::@ID@::processor {

/// First, First + Step and so on up to Last.
struct Numbers {
  int64_t First, Last, Step;
};

/// How instructions with one kind of access calculate their address.
struct Addresses {
  /// What they can add to a register.
  ArrayRef<Numbers> Offsets;
  /// Whether the offset can be the whole address.
  bool Absolute;
  /// Bit N: they can add another register shifted left by N, or subtract it.
  uint32_t Shifts, SubtractedShifts;
};

@ARRAYS@

/// Of 1, 2 and 4 bytes.
constexpr Addresses Loads[] = {
    @LOADS@};
constexpr Addresses Stores[] = {
    @STORES@};

/// What one instruction can add to a register, also by subtracting.
constexpr ArrayRef<Numbers> AddedNumbers = @ADDED@;
/// What one instruction can compare a register with for a branch on equality.
constexpr ArrayRef<Numbers> ComparedNumbers = @COMPARED@;
constexpr unsigned AllocatableRegisters = @REGISTERS@;
constexpr unsigned RegisterBits = @REGISTER_BITS@;
/// From a register, one access or addition reaches everything in so many bytes after it.
constexpr unsigned CommonOffset = @COMMON_OFFSET@;

inline bool contains(ArrayRef<Numbers> All, int64_t Value) {
  return any_of(All, [&](const Numbers &N) {
    return N.First <= Value && Value <= N.Last &&
           (Value - N.First) % N.Step == 0;
  });
}

/// Whether one access of 1, 2 or 4 bytes can use an address: a register if HasBase, plus
/// another one times Scale, plus Offset.
inline bool isLegalAddress(bool IsStore, unsigned Bytes, bool HasBase,
                           int64_t Scale, int64_t Offset) {
  const Addresses &Known =
      (IsStore ? Stores : Loads)[Log2_32(Bytes)];
  if (!HasBase && Scale > 0) {
    // One of the registers is the base.
    HasBase = true;
    --Scale;
  }
  if (Scale == 0)
    return (HasBase || Known.Absolute) && contains(Known.Offsets, Offset);
  uint64_t Factor = Scale < 0 ? -uint64_t(Scale) : uint64_t(Scale);
  if (!HasBase || Offset != 0 || !isPowerOf2_64(Factor) || !isUInt<32>(Factor))
    return false;
  return (Scale < 0 ? Known.SubtractedShifts : Known.Shifts) >>
             Log2_64(Factor) &
         1;
}

} // namespace llvm::@ID@::processor

#endif
