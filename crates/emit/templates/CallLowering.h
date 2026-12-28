#ifndef LLVM_LIB_TARGET_@ID@_CALLLOWERING_H
#define LLVM_LIB_TARGET_@ID@_CALLLOWERING_H

#include "llvm/CodeGen/GlobalISel/CallLowering.h"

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
  /// Places each argument and splits it into Parts. Returns false if one has a
  /// type that is not supported.
  bool assignArguments(ArrayRef<ArgInfo> Arguments,
                       SmallVectorImpl<ArgInfo> &Parts, CCState &State) const;
};

} // namespace llvm

#endif
