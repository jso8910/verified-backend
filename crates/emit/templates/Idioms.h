// Calls, returns and jumps. Each is one pseudo-instruction until
// @ID@AsmPrinter writes the instructions of its idiom.

#ifndef LLVM_LIB_TARGET_@ID@_IDIOMS_H
#define LLVM_LIB_TARGET_@ID@_IDIOMS_H

#include "llvm/ADT/ArrayRef.h"
#include "llvm/MC/MCInst.h"
#include <cstdint>

namespace llvm {
class MachineInstr;
} // namespace llvm

namespace llvm::@ID@ {

/// An operand of an instruction, in the order of LLVM's operands.
struct IdiomOperand {
  enum KindTy : uint8_t {
    Register,
    Immediate,
    /// Where to go.
    Argument,
  };
  KindTy Kind;
  int64_t Value;
};

struct IdiomStep {
  unsigned Opcode;
  ArrayRef<IdiomOperand> Operands;
};

/// The instructions of CALL, CALL_REGISTER, RETURN, JUMP or JUMP_REGISTER. Only
/// the last can have delay slots. Empty for other opcodes, and for
/// CALL_REGISTER if the ISA has no such call.
ArrayRef<IdiomStep> idiomOf(unsigned Opcode);

MCInst build(const IdiomStep &Step, const MCOperand &Argument = MCOperand());

/// Has no effect. Fills delay slots and padding.
MCInst nop();

/// How many delay slots the bundle that starts with MI leaves to
/// @ID@AsmPrinter, which fills them with no-operations.
unsigned freeDelaySlots(const MachineInstr &MI);

} // namespace llvm::@ID@

#endif
