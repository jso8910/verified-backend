// Which operations of the program the instructions calculate, for measuring how much time a
// pattern takes. Only with the option of Marks.h, and nothing may use this to decide
// something.
//
// Instruction selection replaces one operation at a time, from the last one to the first.
// This one is the root of the instructions that take its place, and their marks have its
// number. They can also calculate operations that the root needs: the root covers these. If
// they read the result of an operation from its register instead, it gets instructions of its
// own later, as another root.
//
// Before selection, each operation is recorded as OperationReader reads it, such as
// `(add $3 (shl $_ 2))`. `$3` is the result of operation 3, and `$_` is any other value. An
// operation inside has no register of its own, and belongs to the one around it.

#ifndef LLVM_LIB_TARGET_@ID@_ROOTS_H
#define LLVM_LIB_TARGET_@ID@_ROOTS_H

#include "Marks.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/iterator_range.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/Register.h"

namespace llvm::@ID@ {

class Roots {
public:
  /// Numbers and records the operations of MF, whose selection has not begun. Forgets those
  /// of the function before. Without the option, this records nothing, and the other
  /// functions do nothing.
  void start(MachineFunction &MF);

  /// The origin of all instructions that take the place of MI.
  Origin originOf(const MachineInstr &MI) const;

  /// Records what MI covers. Inserted has all instructions that take its place.
  void finish(MachineInstr &MI,
              iterator_range<MachineBasicBlock::iterator> Inserted) const;

private:
  struct Root {
    /// False if it only passes on the result of an operation, as `and x 1` of a comparison.
    bool IsOperation;
    /// The operations that it needs.
    SmallVector<unsigned, 3> Parts;
  };

  /// Empty without the option. MI stays there until it is selected, so no other instruction
  /// has its address before that.
  DenseMap<const MachineInstr *, unsigned> Numbers;
  DenseMap<unsigned, Root> ByNumber;
  /// The operation whose result is in a register, also if something passes it on.
  DenseMap<Register, unsigned> Calculated;
};

} // namespace llvm::@ID@

#endif
