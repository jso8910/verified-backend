// Shows that the build finds and calls an assembly parser. It parses nothing.
#include "llvm/Support/Compiler.h"

extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@AsmParser() {}
