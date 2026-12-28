// Stubs for unit 17 (branches, long branches, constant islands).

#include "InstrInfo.h"
#include "llvm/Support/ErrorHandling.h"

using namespace llvm;

bool @ID@InstrInfo::analyzeBranch(MachineBasicBlock &MBB,
                                  MachineBasicBlock *&TBB,
                                  MachineBasicBlock *&FBB,
                                  SmallVectorImpl<MachineOperand> &Cond,
                                  bool AllowModify) const {
  return true;
}

unsigned @ID@InstrInfo::removeBranch(MachineBasicBlock &MBB,
                                     int *BytesRemoved) const {
  reportFatalUsageError("branch removal is not implemented yet (unit 17)");
}

unsigned @ID@InstrInfo::insertBranch(MachineBasicBlock &MBB,
                                     MachineBasicBlock *TBB,
                                     MachineBasicBlock *FBB,
                                     ArrayRef<MachineOperand> Cond,
                                     const DebugLoc &DL,
                                     int *BytesAdded) const {
  reportFatalUsageError("branch insertion is not implemented yet (unit 17)");
}

bool @ID@InstrInfo::reverseBranchCondition(
    SmallVectorImpl<MachineOperand> &Cond) const {
  reportFatalUsageError(
      "branch condition reversal is not implemented yet (unit 17)");
}

bool @ID@InstrInfo::isBranchOffsetInRange(unsigned BranchOpc,
                                          int64_t BrOffset) const {
  reportFatalUsageError("branch relaxation is not implemented yet (unit 17)");
}

MachineBasicBlock *
@ID@InstrInfo::getBranchDestBlock(const MachineInstr &MI) const {
  reportFatalUsageError(
      "branch destination lookup is not implemented yet (unit 17)");
}

void @ID@InstrInfo::insertIndirectBranch(MachineBasicBlock &MBB,
                                         MachineBasicBlock &NewDestBB,
                                         MachineBasicBlock &RestoreBB,
                                         const DebugLoc &DL, int64_t BrOffset,
                                         RegScavenger *RS) const {
  reportFatalUsageError(
      "indirect branch insertion is not implemented yet (unit 17)");
}
