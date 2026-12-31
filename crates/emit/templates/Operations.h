// Reads LLVM's operations as the nodes that Rules.h compares with rules. This
// inserts and changes nothing.

#ifndef LLVM_LIB_TARGET_@ID@_OPERATIONS_H
#define LLVM_LIB_TARGET_@ID@_OPERATIONS_H

#include "Rules.h"
#include "llvm/CodeGen/Register.h"
#include <cstdint>
#include <optional>
#include <utility>

namespace llvm {
class GLoadStore;
class MachineInstr;
class MachineRegisterInfo;
} // namespace llvm

namespace llvm::@ID@ {

/// How many operations deep the trees for rules are. Patterns are smaller.
constexpr unsigned MaxDepth = 4;

/// An access by its size: as a rule's operation, and to the stack frame.
struct Access {
  RuleOp Op;
  unsigned FrameOpcode;
};
Access accessOf(const GLoadStore &MI);

/// The stack object and the offset in it, if Reg is such an address.
std::optional<std::pair<int, int64_t>>
frameAddress(const MachineRegisterInfo &MRI, Register Reg);

/// The operations that calculate Reg. Their instructions stay where they are
/// if something else needs them.
RuleSelector::Node tree(RuleSelector &Selector, const MachineRegisterInfo &MRI,
                        Register Reg, unsigned Depth = MaxDepth);
/// The same for the result of MI. Returns nothing if no rule can do that.
RuleSelector::Node operation(RuleSelector &Selector,
                             const MachineRegisterInfo &MRI, MachineInstr &MI,
                             unsigned Depth = MaxDepth,
                             Register Reg = Register());
/// The comparison that is true if Reg is not 0.
RuleSelector::Node condition(RuleSelector &Selector,
                             const MachineRegisterInfo &MRI, Register Reg);

} // namespace llvm::@ID@

#endif
