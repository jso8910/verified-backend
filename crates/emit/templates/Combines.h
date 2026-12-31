// Applies the `combine` rules of the rule files to LLVM's operations.

#ifndef LLVM_LIB_TARGET_@ID@_COMBINES_H
#define LLVM_LIB_TARGET_@ID@_COMBINES_H

#include "llvm/ADT/SmallVector.h"

namespace llvm {
class CombinerHelper;
class GISelCSEInfo;
class MachineInstr;
class MachineIRBuilder;
} // namespace llvm

namespace llvm::@ID@ {

struct Rule;
class StepCosts;

/// Replaces MI by the result of the `combine` rule that saves most. Returns the name
/// of the rule, or null if none saves anything. Works only after the legalizer, whose
/// operations calculate with 32 bits like the rules. CSE is what B uses, and Costs belongs
/// to the function. RandomSteps is for `RuleSelector::combine`, and starts empty.
const char *applyCombineRule(MachineInstr &MI, MachineIRBuilder &B,
                             const CombinerHelper &Helper, GISelCSEInfo &CSE,
                             StepCosts &Costs, SmallVectorImpl<const Rule *> &RandomSteps);

} // namespace llvm::@ID@

#endif
