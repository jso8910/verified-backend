// ABI tables shared across code generation units.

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
/// Bytes that a call pushes, which come before the arguments on the stack.
constexpr int64_t PushedBytes = @PUSHED_BYTES@;
/// NoRegister when the PC has no register role in the ABI.
constexpr MCPhysReg ProgramCounter = @PROGRAM_COUNTER@;

constexpr unsigned StackAlignment = @STACK_ALIGNMENT@;
/// How many new values an access to the stack frame can need at the same time.
/// The work list uses the same number.
constexpr unsigned MaxFrameValues = @MAX_FRAME_VALUES@;
constexpr unsigned MaxStackArgAlignment = @MAX_STACK_ARG_ALIGNMENT@;
constexpr bool HasDelaySlots = @HAS_DELAY_SLOTS@;
/// Whether every access must be aligned to its size.
constexpr bool StrictAlignment = @STRICT_ALIGNMENT@;

/// When a doubleword-aligned argument must start in an even argument register.
enum class EvenRegisterKind : uint8_t { Always, VariadicOnly, Never };

constexpr EvenRegisterKind EvenRegister = EvenRegisterKind::@EVEN_REGISTER@;
constexpr bool SplitArguments = @SPLIT_ARGUMENTS@;
constexpr bool VariadicOnStack = @VARIADIC_ON_STACK@;
constexpr bool ReturnsResultAddress = @RETURNS_RESULT_ADDRESS@;

namespace detail {
@ARRAYS@
} // namespace detail

/// Registers reserved by the ABI (not allocatable), constant ones included. Flags that can
/// change are never here, because LLVM must follow where they are in use.
constexpr ArrayRef<MCPhysReg> ReservedRegs = @RESERVED_REGS@;
/// Argument and return-value registers, in ABI order.
constexpr ArrayRef<MCPhysReg> ArgRegs = @ARG_REGS@;
constexpr ArrayRef<MCPhysReg> RetRegs = @RET_REGS@;
/// MIR target-flag names matching Forms.h's 1-based operator specifiers.
constexpr ArrayRef<std::pair<unsigned, const char *>> TargetFlagNames =
    @TARGET_FLAG_NAMES@;

} // namespace llvm::@ID@

#endif
