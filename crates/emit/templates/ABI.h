// ABI and idiom tables shared across code generation units.

#ifndef LLVM_LIB_TARGET_@ID@_ABI_H
#define LLVM_LIB_TARGET_@ID@_ABI_H

#include "MCTargetDesc/MCTargetDesc.h"
#include "llvm/ADT/ArrayRef.h"
#include "llvm/MC/MCRegister.h"
#include <cstdint>
#include <utility>

namespace llvm::@ID@ {

constexpr MCPhysReg StackPointer = @STACK_POINTER@;
constexpr MCPhysReg FramePointer = @FRAME_POINTER@;
/// NoRegister when the return address lives on the stack.
constexpr MCPhysReg ReturnAddressReg = @RETURN_ADDRESS@;
/// Offset from incoming SP when ReturnAddressReg is NoRegister.
constexpr int32_t ReturnAddressStackOffset = @RETURN_ADDRESS_OFFSET@;
/// NoRegister when the PC has no register role in the ABI.
constexpr MCPhysReg ProgramCounter = @PROGRAM_COUNTER@;

constexpr unsigned StackAlignment = @STACK_ALIGNMENT@;
constexpr unsigned MaxStackArgAlignment = @MAX_STACK_ARG_ALIGNMENT@;
constexpr unsigned DelaySlots = @DELAY_SLOTS@;

/// A hard-wired constant register and its value.
struct ConstantRegister {
  MCPhysReg Register;
  uint32_t Value;
};

/// One operand of the no-operation instruction, in MCInst order.
struct NopOperand {
  bool IsReg;
  int64_t Value;
};

constexpr unsigned NopOpcode = @NOP_OPCODE@;

namespace detail {
@ARRAYS@
} // namespace detail

/// Registers reserved by the ABI (not allocatable), constant ones included.
constexpr ArrayRef<MCPhysReg> ReservedRegs = @RESERVED_REGS@;
/// Hard-wired constant registers.
constexpr ArrayRef<ConstantRegister> ConstantRegs = @CONSTANT_REGS@;
/// One-bit flag registers, clobbered by calls.
constexpr ArrayRef<MCPhysReg> FlagRegs = @FLAG_REGS@;
/// Argument and return-value registers, in ABI order.
constexpr ArrayRef<MCPhysReg> ArgRegs = @ARG_REGS@;
constexpr ArrayRef<MCPhysReg> RetRegs = @RET_REGS@;
/// Operands of the no-operation instruction.
constexpr ArrayRef<NopOperand> NopOperands = @NOP_OPERANDS@;
/// MIR target-flag names matching Forms.h's 1-based operator specifiers.
constexpr ArrayRef<std::pair<unsigned, const char *>> TargetFlagNames =
    @TARGET_FLAG_NAMES@;

} // namespace llvm::@ID@

#endif
