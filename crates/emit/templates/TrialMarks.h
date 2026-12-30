// A trial that is not meant to be merged: marks on the instructions of rules,
// and a last pass that counts what is left of them.

#ifndef LLVM_LIB_TARGET_@ID@_TRIALMARKS_H
#define LLVM_LIB_TARGET_@ID@_TRIALMARKS_H

#include "llvm/ADT/DenseMap.h"
#include <cstdint>
#include <vector>

namespace llvm {
class MachineInstr;
} // namespace llvm

namespace llvm::@ID@ {

/// What a mark says. A mark is a number, the index of this plus 1.
struct TrialMark {
  /// Counts the uses of rules in this function.
  uint32_t Use;
  uint16_t Rule;
  uint8_t Position;
  /// Whether the rule stayed together in a pseudo-instruction.
  bool WasPseudo;
  /// Whether this use is a copy between two instructions of another rule.
  bool IsNested;
};

/// All marks of a function.
struct TrialMarks {
  std::vector<TrialMark> Marks;
  uint32_t NumUses = 0;
  /// Only for the kind of mark that is a table.
  DenseMap<const MachineInstr *, uint32_t> ByAddress;
};

/// Whether marks are switched on.
bool trialMarksRules();

/// Marks MI, which is in a function already.
void trialMark(MachineInstr &MI, const TrialMark &Mark);

} // namespace llvm::@ID@

#endif
