#include "TargetInfo.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/Compiler.h"
#include "llvm/TargetParser/VBTargetConstants.h"

using namespace llvm;

Target &llvm::getThe@ID@Target() {
  static Target TheTarget;
  return TheTarget;
}

extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@TargetInfo() {
  RegisterTarget<VB::@ID@::Arch> X(getThe@ID@Target(), "@NAME@",
                                   "Test target without instructions", "@ID@");
}

// LLVM calls this for every target. There is nothing to register.
extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@TargetMC() {}
