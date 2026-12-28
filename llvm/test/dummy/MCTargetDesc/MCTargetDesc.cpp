#include "llvm/Support/Compiler.h"

// LLVM calls this for every target. LLVMInitialize@ID@Disassembler does its
// work.
extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@TargetMC() {}
