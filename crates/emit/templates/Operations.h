// Reads LLVM's operations as the nodes that Rules.h compares with rules. This
// inserts and changes nothing.

#ifndef LLVM_LIB_TARGET_@ID@_OPERATIONS_H
#define LLVM_LIB_TARGET_@ID@_OPERATIONS_H

#include "Rules.h"
#include "llvm/CodeGen/Register.h"
#include "llvm/IR/InstrTypes.h"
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

/// Whether an access of at most a word has less alignment than the ISA requires.
bool isUnderaligned(uint64_t Bits, uint64_t AlignInBits);

/// The stack object and the offset in it, if Reg is such an address.
std::optional<std::pair<int, int64_t>>
frameAddress(const MachineRegisterInfo &MRI, Register Reg);

/// The condition of LLVM's comparison that does the same as one of the rules.
CmpInst::Predicate predicateOf(RuleOp Comparison);

/// Makes the nodes of Selector for LLVM's operations.
class OperationReader {
public:
  using Node = RuleSelector::Node;

  enum PurposeTy {
    /// The instructions of a rule take the place of the operations.
    Selecting,
    /// Other operations of LLVM's take their place.
    Combining,
  };

private:
  RuleSelector &Selector;
  const MachineRegisterInfo &MRI;
  PurposeTy Purpose;

public:
  OperationReader(RuleSelector &Selector, const MachineRegisterInfo &MRI,
                  PurposeTy Purpose = Selecting)
      : Selector(Selector), MRI(MRI), Purpose(Purpose) {}

  /// The operations that calculate Reg. Their instructions stay where they are
  /// if something else needs them.
  Node tree(Register Reg, unsigned Depth = MaxDepth);
  /// The same for the result of MI. Returns nothing if no rule can do that.
  Node operation(MachineInstr &MI, unsigned Depth = MaxDepth,
                 Register Reg = Register());
  /// The comparison that is true if Reg is not 0.
  Node condition(Register Reg);
  /// A load or store with the operations that calculate its operands.
  Node access(GLoadStore &MI);
};

} // namespace llvm::@ID@

#endif
