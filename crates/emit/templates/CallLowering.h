#ifndef LLVM_LIB_TARGET_@ID@_CALLLOWERING_H
#define LLVM_LIB_TARGET_@ID@_CALLLOWERING_H

#include "llvm/CodeGen/GlobalISel/CallLowering.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"

namespace llvm {

class CCState;
class @ID@TargetLowering;

/// Passes arguments and results as the ABI wants. Clang has already replaced
/// what goes by pointer, and widened narrow integers.
class @ID@CallLowering : public CallLowering {
public:
  explicit @ID@CallLowering(const @ID@TargetLowering &TLI);

  bool canLowerReturn(MachineFunction &MF, CallingConv::ID CallConv,
                      SmallVectorImpl<BaseArgInfo> &Outs,
                      bool IsVarArg) const override;

  bool lowerReturn(MachineIRBuilder &MIRBuilder, const Value *Val,
                   ArrayRef<Register> VRegs,
                   FunctionLoweringInfo &FLI) const override;

  bool lowerFormalArguments(MachineIRBuilder &MIRBuilder, const Function &F,
                            ArrayRef<ArrayRef<Register>> VRegs,
                            FunctionLoweringInfo &FLI) const override;

  bool lowerCall(MachineIRBuilder &MIRBuilder,
                 CallLoweringInfo &Info) const override;

  bool enableBigEndian() const override { return true; }

private:
  /// A structure that the caller passes in memory (`byval`). Its first words
  /// can be in registers, and the rest is on the stack.
  struct Structure {
    /// Its address in the caller, or of the copy in the callee.
    Register Address;
    /// Where the caller has the address from, if that is known.
    const Value *Source;
    uint64_t Size;
    Align Alignment;
    /// The offset in the stack arguments of what is not in registers.
    int64_t Offset;
    /// The values of the words in registers.
    SmallVector<Register, 8> Words;

    uint64_t bytesInRegisters() const { return 4 * Words.size(); }
    bool isOnStack() const { return Size > bytesInRegisters(); }
  };

  /// Places each argument and splits it into Parts. A structure in memory adds
  /// only its words in registers to Parts, and an entry to Structures. Returns
  /// false if an argument has a type that is not supported.
  bool assignArguments(ArrayRef<ArgInfo> Arguments,
                       SmallVectorImpl<ArgInfo> &Parts,
                       SmallVectorImpl<Structure> &Structures,
                       CCState &State) const;

  /// Gives the callee the address of its own copy.
  void takeStructure(MachineIRBuilder &Builder, const Structure &S) const;

  /// Copies the words of a structure that go on the stack, once the call has
  /// its space there. This can call memcpy, which changes argument registers.
  void copyToStack(MachineIRBuilder &Builder, const Structure &S) const;

  /// Puts the words of structures where the callee expects them, except that
  /// those in registers only become values.
  void passStructures(MachineIRBuilder &Builder,
                      ArrayRef<Structure> Structures) const;

  /// Makes a call instruction, and what it needs to reach the function.
  /// insertCall adds it after the code for the arguments.
  MachineInstrBuilder prepareCall(MachineIRBuilder &MIRBuilder,
                                  MachineOperand Callee,
                                  CallingConv::ID CC) const;
  void insertCall(MachineIRBuilder &MIRBuilder, MachineInstrBuilder Call) const;
};

} // namespace llvm

#endif
