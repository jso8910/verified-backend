#ifndef LLVM_LIB_TARGET_@ID@_INSTRUCTIONSELECTOR_H
#define LLVM_LIB_TARGET_@ID@_INSTRUCTIONSELECTOR_H

#include "llvm/CodeGen/GlobalISel/InstructionSelector.h"

namespace llvm {

class @ID@RegisterBankInfo;
class @ID@Subtarget;
class @ID@TargetMachine;

// Owned by unit 15.
InstructionSelector *
create@ID@InstructionSelector(const @ID@TargetMachine &TM,
                              const @ID@Subtarget &STI,
                              const @ID@RegisterBankInfo &RBI);

} // namespace llvm

#endif
