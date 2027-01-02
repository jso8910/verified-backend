// The rules as a small library that a compiler for trials loads. Only
// `vb generate --for-trials` writes this folder. The final compiler has its
// rules built in, and nothing that could load others.

#ifndef LLVM_LIB_TARGET_@ID@_TRIAL_RULETABLE_H
#define LLVM_LIB_TARGET_@ID@_TRIAL_RULETABLE_H

#include "../Rules.h"
#include <utility>

namespace llvm::@ID@ {

/// What Rules.inc defines for Rules.cpp, by the same names.
struct RuleTable {
  ArrayRef<RuleOpInfo> OperationInfo;
  ArrayRef<std::pair<unsigned, RuleOp>> Opcodes;
  ArrayRef<Rule> Rules;
  ArrayRef<ArrayRef<uint16_t>> RulesByOperation;
  bool AdditionsChangeNothingElse;
  ArrayRef<Rule> Combines;
  ArrayRef<ArrayRef<uint16_t>> CombinesByOperation;
};

} // namespace llvm::@ID@

/// Names everything that the compiler and the library must have in common. It is the
/// same text in both only if one version of `vb` wrote both for the same ISA, build
/// options and pseudo-instructions.
#define VB_FINGERPRINT                                                         \
  "vb-trial-"                                                                  \
  "@FINGERPRINT@"

#endif
