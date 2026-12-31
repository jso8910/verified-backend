// Applies the `combine` rules of the rule files to LLVM's operations.

#ifndef LLVM_LIB_TARGET_@ID@_COMBINES_H
#define LLVM_LIB_TARGET_@ID@_COMBINES_H

namespace llvm {
class CombinerHelper;
class GISelCSEInfo;
class MachineInstr;
class MachineIRBuilder;
} // namespace llvm

namespace llvm::@ID@ {

/// Replaces MI by the result of the first `combine` rule that fits. Returns the
/// name of the rule, or null if none fits. Works only after the legalizer, whose
/// operations calculate with 32 bits like the rules. CSE is what B uses.
const char *applyCombineRule(MachineInstr &MI, MachineIRBuilder &B,
                             const CombinerHelper &Helper, GISelCSEInfo &CSE);

} // namespace llvm::@ID@

#endif
