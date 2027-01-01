// Compares what the program costs before and after a `combine` rule.

#ifndef LLVM_LIB_TARGET_@ID@_STEPCOSTS_H
#define LLVM_LIB_TARGET_@ID@_STEPCOSTS_H

#include "Operations.h"
#include "Rules.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/SetVector.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringRef.h"
#include "llvm/CodeGen/GlobalISel/GISelChangeObserver.h"
#include "llvm/CodeGen/Register.h"
#include <map>
#include <memory>
#include <optional>

namespace llvm {
class GISelCSEInfo;
class MachineFunction;
class MachineInstr;
class MachineRegisterInfo;
} // namespace llvm

namespace llvm::@ID@ {

/// The operands of an operation with its block, opcode and type.
using OperationKey = SmallVector<int64_t, 6>;
/// The operations of the function that LLVM's builder can use again. Those with the same
/// key are equal.
using EqualOperations = std::map<OperationKey, SmallSetVector<MachineInstr *, 1>>;

/// What instruction selection will make of a function. It reads trees of operations and
/// starts with the last one, so it only calculates a value in a register if another
/// instruction reads it there. An operation that all its users contain costs nothing.
///
/// This knows the price of each value, and how many instructions read it. A step only
/// changes the prices of what contains the changed operations. If these then read other
/// values, those can begin or stop to be needed, and so on. So the change is the one of
/// the whole function, but takes only time for what differs.
///
/// It learns from LLVM's messages what changed in the function, and inserts nothing.
class StepCosts final : public GISelChangeObserver {
public:
  /// Nothing happens until the first question.
  /// CSE is what LLVM's builder asks for equal operations.
  StepCosts(MachineFunction &MF, GISelCSEInfo &CSE,
            GISelObserverWrapper *Observers);

  /// How the cost of the function changes if C replaces MI, or nothing if the cost of
  /// something that changes is not known before or after the step. Selector made C.
  std::optional<RuleSelector::Change>
  changeOf(MachineInstr &MI, RuleSelector &Selector,
           const RuleSelector::Combination &C);

  /// Must be called before C replaces MI, so that LLVM's builder uses the same operations
  /// again as the comparison.
  void willApply(MachineInstr &MI, RuleSelector &Selector,
                 const RuleSelector::Combination &C);
  /// For the hidden option that compares each step with the whole function. Called when
  /// LLVM has removed what nobody needs after the step.
  void checkLastStep();

  void erasingInstr(MachineInstr &MI) override;
  void createdInstr(MachineInstr &MI) override;
  void changingInstr(MachineInstr &MI) override;
  void changedInstr(MachineInstr &MI) override;

private:
  /// What some instructions cost, and which registers they read.
  struct Price {
    uint64_t Cycles = 0;
    uint64_t Bytes = 0;
    bool IsKnown = true;
    SmallVector<Register, 4> Read;
  };
  using PriceRef = std::shared_ptr<const Price>;

  /// What contains certain values.
  struct Region {
    SmallSetVector<Register, 16> Values;
    /// Instructions that are there also if nobody reads a result.
    SmallSetVector<MachineInstr *, 8> Others;
  };

  /// The prices that change.
  struct Changes {
    SmallSetVector<Register, 16> Values;
    /// Of instructions that are there also if nobody reads a result.
    SmallVector<PriceRef, 4> Lost, Gained;
  };

  struct Outcome {
    int64_t Cycles = 0;
    int64_t Bytes = 0;
    bool IsKnown = true;
    /// How many more instructions read each register.
    DenseMap<Register, int> Readers;
    /// The new prices of values, or null for those that are not needed afterwards.
    DenseMap<Register, PriceRef> Values;
  };

  /// A step of a rule, for the hidden option.
  struct LastStep {
    StringRef Rule;
    RuleSelector::Change Planned;
    /// Whether an expression changes that sees the step only through the condition of a
    /// `select`. The comparison leaves these out.
    bool IsInCondition = false;
  };

  PriceRef priceOf(RuleSelector &Selector, RuleSelector::Node N, Register Result,
                   ArrayRef<Register> Operands) const;
  PriceRef priceOfAccess(RuleSelector &Selector, MachineInstr &Access,
                         const PlannedStep *Step) const;
  PriceRef priceOfValue(RuleSelector &Selector, Register Reg,
                        const PlannedStep *Step) const;
  PriceRef priceOfOther(RuleSelector &Selector, MachineInstr &MI,
                        const PlannedStep *Step) const;
  PriceRef priceNow(Register Reg) const;

  void noteOperands(const MachineInstr &MI);
  void forgetKey(const MachineInstr &MI);
  void update();
  Region regionOf(ArrayRef<Register> Starts, ArrayRef<OperationReader> Readers,
                  bool FollowsConditions) const;
  Outcome follow(const Changes &C,
                 function_ref<PriceRef(Register)> PriceAfter);
  std::optional<RuleSelector::Change>
  compare(MachineInstr &MI, RuleSelector &Selector,
          const RuleSelector::Combination &C, LastStep *Last);

  MachineFunction &MF;
  const MachineRegisterInfo &MRI;
  GISelCSEInfo &CSE;
  GISelObserverWrapper *Observers;
  bool HasStarted = false;

  /// The prices of all needed values, and of some others.
  DenseMap<Register, PriceRef> Values;
  DenseMap<const MachineInstr *, PriceRef> Others;
  /// How many needed instructions read each register.
  DenseMap<Register, unsigned> Readers;
  /// Whether several operations use a value. Then a tree that contains it costs less.
  DenseMap<Register, bool> Shared;
  EqualOperations Equal;
  /// The key under which Equal has each operation.
  DenseMap<const MachineInstr *, OperationKey> Keys;
  RuleSelector::Change Total = {0, 0};

  // What changed since the last question.
  SmallSetVector<MachineInstr *, 16> Changed;
  SmallSetVector<Register, 16> Redefined;
  SmallSetVector<Register, 16> Used;
  SmallVector<PriceRef, 4> Lost;

  std::optional<LastStep> Last;
};

} // namespace llvm::@ID@

#endif
