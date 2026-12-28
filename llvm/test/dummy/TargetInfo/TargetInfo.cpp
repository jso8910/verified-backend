#include "TargetInfo.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/Compiler.h"
#include "llvm/TargetParser/VBTargetConstants.h"

using namespace llvm;

Target &llvm::get@ID@Target() {
  static Target TheTarget;
  return TheTarget;
}

extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@TargetInfo() {
  RegisterTarget<VB::@ID@::Arch> X(get@ID@Target(), "@NAME@",
                                   "Generated target", "@ID@");
}
