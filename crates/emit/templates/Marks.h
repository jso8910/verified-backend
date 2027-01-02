// Marks that say which rule wrote each instruction, for measuring where the time
// goes. Only a hidden option switches them on. They must never change the code:
// nothing may ask for a mark to decide something.
//
// An instruction carries its mark in `PCSections`. LLVM copies that with the
// instruction, and does not look at it when it compares two. Before the code is
// printed, `takeMarks` moves the marks away, because LLVM would write sections for
// them.
//
// The same option counts how often each function uses each rule. It also writes the program's
// operations, and which of them the instructions of each one calculate: see Roots.h.

#ifndef LLVM_LIB_TARGET_@ID@_MARKS_H
#define LLVM_LIB_TARGET_@ID@_MARKS_H

#include "llvm/ADT/ArrayRef.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/StringRef.h"
#include <optional>
#include <string>
#include <vector>

namespace llvm {
class MachineFunction;
class MachineInstr;
class MDNode;
} // namespace llvm

namespace llvm::@ID@ {

/// Whether the option is on.
bool marksRules();

/// What an instruction is for, if the program did not ask for it. Each is a fact of
/// its own, and nothing here says which of them belong together.
enum class Purpose {
  Copy,
  /// Copies an operand that the next instruction overwrites. Only after register
  /// allocation: a copy that LLVM makes for this before is like its others.
  TiedCopy,
  /// Saves or restores a value for which no register was left.
  Spill,
  /// Saves or restores a register of the caller.
  SavedRegister,
  /// Moves the stack or frame pointer. A stack variable of variable size moves it with a
  /// copy, which has only `Copy`.
  StackPointer,
  /// Gets the address of a jump that is too far for one instruction.
  LongJump,
};

/// Why an instruction is there, besides the rule that wrote it. Without the option, its mark
/// is always empty.
class Origin {
public:
  Origin() = default;
  explicit Origin(Purpose P) { add(P); }

  /// That of the instructions that take the place of the operation with this number. It is
  /// unique in the function.
  static Origin ofRoot(unsigned Number);

  /// That of an instruction that others replace.
  static Origin of(const MachineInstr &MI);

  void add(Purpose P);

  /// Marks MI. Rule is empty if MI stands for instructions that other rules write later.
  void mark(MachineInstr &MI, StringRef Rule) const;

private:
  /// As in the mark, such as `:copy:spill`.
  std::string Text;
  std::optional<unsigned> Root;
};

/// The mark of MI, or null if it has none. Only for handing it on to an instruction that takes
/// the place of MI.
const MDNode *markOf(const MachineInstr &MI);

/// Removes the marks from the instructions, and returns the symbol for each. Without the
/// option, there are none. It is an internal error if an instruction that only rules write
/// has no mark.
DenseMap<const MachineInstr *, std::string> takeMarks(MachineFunction &MF);

/// Counts one more place where MF uses this rule. Does nothing without the option.
void countUse(MachineFunction &MF, StringRef Rule);

/// Keeps what one operation of the program calculates. Tree is written like a pattern, and
/// Roots.h explains it. IsShared says whether several places need the result.
void recordOperation(MachineFunction &MF, unsigned Number, bool IsShared,
                     StringRef Tree);

/// Keeps which operations the instructions of this root calculate.
void recordCovered(MachineFunction &MF, unsigned Root,
                   ArrayRef<unsigned> Operations);

/// The symbols for the start of MF. Those that say how often it uses each rule, such as
/// `$uses:add_imm:3`, are in the order of the names, and a rule without a use has none. Then
/// come those with its operations, in the order in which they were recorded.
std::vector<std::string> symbolsOf(const MachineFunction &MF);

} // namespace llvm::@ID@

#endif
