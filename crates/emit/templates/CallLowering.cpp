// Stub for unit 13 (calls).

#include "CallLowering.h"
#include "TargetLowering.h"
#include "llvm/IR/Function.h"
#include "llvm/Support/ErrorHandling.h"

using namespace llvm;

@ID@CallLowering::@ID@CallLowering(const @ID@TargetLowering &TLI)
    : CallLowering(&TLI) {}

bool @ID@CallLowering::lowerReturn(MachineIRBuilder &MIRBuilder,
                                   const Value *Val, ArrayRef<Register> VRegs,
                                   FunctionLoweringInfo &FLI,
                                   Register SwiftErrorVReg) const {
  reportFatalUsageError("lowering returns is not implemented yet (unit 13)");
}

bool @ID@CallLowering::lowerFormalArguments(MachineIRBuilder &MIRBuilder,
                                            const Function &F,
                                            ArrayRef<ArrayRef<Register>> VRegs,
                                            FunctionLoweringInfo &FLI) const {
  if (F.arg_empty() && !F.isVarArg())
    return true;
  reportFatalUsageError(
      "lowering formal arguments is not implemented yet (unit 13)");
}

bool @ID@CallLowering::lowerCall(MachineIRBuilder &MIRBuilder,
                                 CallLoweringInfo &Info) const {
  reportFatalUsageError("lowering calls is not implemented yet (unit 13)");
}
