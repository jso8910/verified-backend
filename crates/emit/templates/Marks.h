// Marks that say which rule wrote each instruction, for measuring where the time
// goes. Only a hidden option switches them on. They must never change the code:
// nothing may ask for a mark to decide something.
//
// An instruction carries its mark in `PCSections`. LLVM copies that with the
// instruction, and does not look at it when it compares two. Before the code is
// printed, `takeMarks` moves the marks away, because LLVM would write sections for
// them.
//
// The same option counts how often each function uses each rule.

#ifndef LLVM_LIB_TARGET_@ID@_MARKS_H
#define LLVM_LIB_TARGET_@ID@_MARKS_H

#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/StringRef.h"
#include <string>
#include <vector>

namespace llvm {
class MachineFunction;
class MachineInstr;
} // namespace llvm

namespace llvm::@ID@ {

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

/// Why an instruction is there, besides the rule that wrote it. Always empty without
/// the option.
class Origin {
public:
  Origin() = default;
  explicit Origin(Purpose P) { add(P); }

  /// That of an instruction that others replace.
  static Origin of(const MachineInstr &MI);

  void add(Purpose P);

  /// Marks MI. Rule is empty if MI stands for instructions that other rules write later.
  void mark(MachineInstr &MI, StringRef Rule) const;

private:
  /// As in the mark, such as `:copy:spill`.
  std::string Text;
};

/// Removes the marks from the instructions, and returns the symbol for each. Without the
/// option, there are none. It is an internal error if an instruction that only rules write
/// has no mark.
DenseMap<const MachineInstr *, std::string> takeMarks(MachineFunction &MF);

/// Counts one more place where MF uses this rule. Does nothing without the option.
void countUse(MachineFunction &MF, StringRef Rule);

/// The symbols that say how often MF uses each rule, such as `$uses:add_imm:3`, in the order
/// of the names. A rule without a use has none.
std::vector<std::string> symbolsOfUses(const MachineFunction &MF);

} // namespace llvm::@ID@

#endif
