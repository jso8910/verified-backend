#ifndef LLVM_LIB_TARGET_@ID@_MACHINEFUNCTIONINFO_H
#define LLVM_LIB_TARGET_@ID@_MACHINEFUNCTIONINFO_H

#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/Register.h"
#include <map>
#include <string>
#include <vector>

namespace llvm {

/// What lowering a function's arguments leaves for later passes.
struct @ID@MachineFunctionInfo : MachineFunctionInfo {
  /// The stack object with the first variadic argument, which the others
  /// follow.
  int VariadicArguments = 0;
  /// Where the caller wants the result, if that is an argument.
  Register ResultAddress;

  /// Stack slots for registers that long jumps need, if there may be any.
  SmallVector<int, 2> JumpSlots;
  /// The blocks that restore the registers of long jumps before their targets.
  SmallPtrSet<const MachineBasicBlock *, 8> RestoreBlocks;
  /// Whether an error about long jumps was reported, so that nobody sees the code.
  bool GaveUpLongJumps = false;

  /// In how many places each rule was used, by its name. Only Marks.cpp reads and changes
  /// this, and it is empty without the option there.
  std::map<std::string, unsigned> Uses;
  /// The symbols with the operations just before selection, and with those that each root
  /// covers. The same holds for these.
  std::vector<std::string> Operations;

  @ID@MachineFunctionInfo(const Function &F, const TargetSubtargetInfo *STI) {}

  MachineFunctionInfo *
  clone(BumpPtrAllocator &Allocator, MachineFunction &DestMF,
        const DenseMap<MachineBasicBlock *, MachineBasicBlock *> &Src2DstMBB)
      const override {
    return DestMF.cloneInfo<@ID@MachineFunctionInfo>(*this);
  }
};

} // namespace llvm

#endif
