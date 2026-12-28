#ifndef LLVM_LIB_TARGET_@ID@_MCTARGETDESC_MCTARGETDESC_H
#define LLVM_LIB_TARGET_@ID@_MCTARGETDESC_MCTARGETDESC_H

#include "llvm/ADT/bit.h"
#include "llvm/MC/MCFixup.h"
#include <cstdint>
#include <memory>

namespace llvm {
class MCAsmBackend;
class MCCodeEmitter;
class MCContext;
class MCInstrInfo;
class MCObjectTargetWriter;
class MCRegisterInfo;
class MCSubtargetInfo;
class MCTargetOptions;
class Target;

namespace @ID@ {
struct RelocationInfo;

constexpr endianness DataOrder = endianness::@DATA_ORDER@;
constexpr endianness InstructionOrder = endianness::@INSTRUCTION_ORDER@;
/// Addresses of instructions are multiples of this.
constexpr unsigned InstructionAlignment = @INSTRUCTION_ALIGNMENT@;
/// Size of the longest instruction in bytes.
constexpr unsigned MaxInstructionSize = @MAX_INSTRUCTION_SIZE@;

/// Fixups from here on, one for each form, fill in the distance to a word that
/// the instruction loads. They are for ABIs that have no relocation for that, so
/// the word must be in the same section.
constexpr unsigned FirstWordFixupKind = FirstTargetFixupKind + 256;

/// The relocation for a fixup, or null. IsPCRel says whether the value is
/// relative to the fixup's place.
const RelocationInfo *relocationFor(const MCFixup &Fixup, bool IsPCRel);
} // namespace @ID@

MCAsmBackend *create@ID@AsmBackend(const Target &, const MCSubtargetInfo &,
                                   const MCRegisterInfo &,
                                   const MCTargetOptions &);
MCCodeEmitter *create@ID@CodeEmitter(const MCInstrInfo &, MCContext &Ctx);
std::unique_ptr<MCObjectTargetWriter> create@ID@ELFObjectWriter();

} // namespace llvm

#define GET_REGINFO_ENUM
#include "@ID@GenRegisterInfo.inc"

#define GET_INSTRINFO_ENUM
#include "@ID@GenInstrInfo.inc"

#define GET_SUBTARGETINFO_ENUM
#include "@ID@GenSubtargetInfo.inc"

#endif
