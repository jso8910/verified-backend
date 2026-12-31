// Compares what the program costs before and after a `combine` rule.

#ifndef LLVM_LIB_TARGET_@ID@_STEPCOSTS_H
#define LLVM_LIB_TARGET_@ID@_STEPCOSTS_H

#include "Operations.h"
#include "Rules.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/SetVector.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/CodeGen/Register.h"
#include <optional>

namespace llvm {
class MachineInstr;
class MachineRegisterInfo;
} // namespace llvm

namespace llvm::@ID@ {

/// The costs around one instruction MI, which `combine` rules may replace. Instruction
/// selection reads trees of operations, so another way to calculate MI can change how
/// each expression that contains it is written. These are the region of MI:
///
/// - Its outermost expressions are branches, loads, stores and all values that something
///   else needs in a register.
/// - Each costs what the search of selection finds, for the program as it is and as it
///   would be. Values that these instructions read from a register are calculated once
///   more, if nothing outside the region needs them. Otherwise they are there anyway.
///
/// This inserts and changes nothing.
class StepCosts {
public:
  StepCosts(MachineInstr &MI, RuleSelector &Selector,
            const MachineRegisterInfo &MRI);

  /// How the cost of the region changes, or nothing if it is not known before or after
  /// the step.
  std::optional<RuleSelector::Change>
  changeOf(const RuleSelector::Combination &C);

private:
  /// What some instructions cost, and which registers they read.
  struct Price {
    uint64_t Cycles = 0;
    uint64_t Bytes = 0;
    SmallVector<Register, 4> Read;
  };
  using MaybePrice = std::optional<Price>;
  struct Side;

  void findRegion();
  PlannedStep plan(const RuleSelector::Combination &C);
  MaybePrice priceOf(RuleSelector::Node N, Register Result);
  MaybePrice priceOfValue(Register Reg, const PlannedStep *Step);
  MaybePrice priceOfOutermost(MachineInstr &Outer, const PlannedStep *Step);
  bool isInside(Register Reg, unsigned Levels = MaxDepth);

  MachineInstr &MI;
  RuleSelector &Selector;
  const MachineRegisterInfo &MRI;

  /// The branches, loads and stores that contain MI, or that are MI.
  SmallSetVector<MachineInstr *, 4> Accesses;
  /// All values that contain MI, with its own result.
  SmallSetVector<Register, 8> Above;
  /// Those that something else needs.
  SmallSetVector<Register, 4> Needed;
  /// Values under MI that something outside the region needs, although the pattern covers
  /// them.
  SmallSetVector<Register, 4> Kept;
  /// See isInside.
  DenseMap<Register, bool> Inside;

  // The program before the step is the same for all rules.
  DenseMap<Register, MaybePrice> ValuesBefore;
  DenseMap<const MachineInstr *, MaybePrice> AccessesBefore;
};

} // namespace llvm::@ID@

#endif
