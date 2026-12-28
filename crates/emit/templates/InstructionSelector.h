#ifndef LLVM_LIB_TARGET_@ID@_INSTRUCTIONSELECTOR_H
#define LLVM_LIB_TARGET_@ID@_INSTRUCTIONSELECTOR_H

#include "llvm/CodeGen/GlobalISel/InstructionSelector.h"

namespace llvm {

class @ID@RegisterBankInfo;

InstructionSelector *
create@ID@InstructionSelector(const @ID@RegisterBankInfo &RBI);

} // namespace llvm

#endif
