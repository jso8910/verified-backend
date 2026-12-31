// Reads LLVM's operations as the nodes that Rules.h compares with rules. This
// inserts and changes nothing.

#ifndef LLVM_LIB_TARGET_@ID@_OPERATIONS_H
#define LLVM_LIB_TARGET_@ID@_OPERATIONS_H

#include "Rules.h"
#include "llvm/ADT/ArrayRef.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/CodeGen/Register.h"
#include "llvm/IR/InstrTypes.h"
#include <cstdint>
#include <optional>
#include <utility>

namespace llvm {
class GLoadStore;
class MachineInstr;
class MachineMemOperand;
class MachineRegisterInfo;
} // namespace llvm

namespace llvm::@ID@ {

/// How many operations deep the trees for rules are. Patterns are smaller. Constants, and
/// casts between pointer and number, do not count.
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

/// An operation that a `combine` rule would add.
struct NewOperation {
  enum KindTy : uint8_t {
    Operation,
    Constant,
    /// A copy of the only operand that has one number for all uses.
    Freeze,
  };
  KindTy Kind;
  RuleOp Op = RuleOp::Value;
  SmallVector<Register, 3> Operands;
  SmallVector<MachineMemOperand *, 1> Memory;
  int64_t Number = 0;
};

/// What a `combine` rule would change. Nothing of it is there yet, and the registers of
/// new operations are only numbers that no real register has.
struct PlannedStep {
  /// The instruction that the rule replaces.
  const MachineInstr &Old;
  /// Its result, if it has one. This stays the register of what replaces it.
  Register Result;
  /// If the result becomes a value that is there already, the register of that.
  Register Same;
  /// By their registers. A store or branch has none.
  DenseMap<Register, NewOperation> New;
  /// How often the new operations use each register.
  DenseMap<Register, unsigned> Uses;
  /// The instructions that are gone afterwards. A branch stays, but not its condition.
  SmallPtrSet<const MachineInstr *, 8> Gone;

  PlannedStep(const MachineInstr &Old, Register Result)
      : Old(Old), Result(Result) {}
};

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
  /// If this is not null, everything is read as it would be after this step.
  const PlannedStep *Step;

public:
  OperationReader(RuleSelector &Selector, const MachineRegisterInfo &MRI,
                  PurposeTy Purpose = Selecting,
                  const PlannedStep *Step = nullptr)
      : Selector(Selector), MRI(MRI), Purpose(Purpose), Step(Step) {}

  /// The operations that calculate Reg. Their instructions stay where they are
  /// if something else needs them.
  Node tree(Register Reg, unsigned Depth = MaxDepth);
  /// The same for the result of MI. Returns nothing if no rule can do that.
  Node operation(MachineInstr &MI, unsigned Depth = MaxDepth,
                 Register Reg = Register());
  Node operation(const NewOperation &New, unsigned Depth = MaxDepth,
                 Register Reg = Register());
  /// The comparison that is true if Reg is not 0.
  Node condition(Register Reg);
  /// A load or store with the operations that calculate its operands.
  Node access(GLoadStore &MI);
  /// The same for an access at Address. A load has no Value.
  Node access(RuleOp Op, Register Address, Register Value,
              ArrayRef<MachineMemOperand *> Memory);

  /// The register from which Reg is copied, or that would take its place.
  Register source(Register Reg) const;
  /// Whether MI only passes on the value of its operand Reg, and the reader looks
  /// through it.
  bool passesOn(const MachineInstr &MI, Register Reg) const;
  /// Whether the value of Reg is needed at more than one place, also twice by one
  /// instruction. Debug information does not count, because it must not change the code.
  bool isShared(Register Reg) const;

private:
  const NewOperation *planned(Register Reg) const;
  bool isBooleanMask(const MachineInstr &MI) const;
};

/// Whether an operation around MI can read it as a part of its own tree.
bool isExpression(const MachineInstr &MI);

} // namespace llvm::@ID@

#endif
