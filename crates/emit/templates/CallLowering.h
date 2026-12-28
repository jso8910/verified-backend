#ifndef LLVM_LIB_TARGET_@ID@_CALLLOWERING_H
#define LLVM_LIB_TARGET_@ID@_CALLLOWERING_H

#include "ABI.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "llvm/CodeGen/GlobalISel/CallLowering.h"

namespace llvm {

class @ID@TargetLowering;

// Owned by unit 13.
class @ID@CallLowering : public CallLowering {
public:
  explicit @ID@CallLowering(const @ID@TargetLowering &TLI);

  bool enableBigEndian() const override {
    return @ID@::DataOrder == endianness::big;
  }

  using CallLowering::lowerReturn;
  bool lowerReturn(MachineIRBuilder &MIRBuilder, const Value *Val,
                   ArrayRef<Register> VRegs, FunctionLoweringInfo &FLI,
                   Register SwiftErrorVReg) const override;

  bool lowerFormalArguments(MachineIRBuilder &MIRBuilder, const Function &F,
                            ArrayRef<ArrayRef<Register>> VRegs,
                            FunctionLoweringInfo &FLI) const override;

  using CallLowering::lowerCall;
  bool lowerCall(MachineIRBuilder &MIRBuilder,
                 CallLoweringInfo &Info) const override;
};

} // namespace llvm

#endif
