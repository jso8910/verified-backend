// Stubs for unit 16 (frames, spills, copies, pseudo expansion, delay slots).

#include "FrameLowering.h"
#include "InstrInfo.h"
#include "RegisterInfo.h"
#include "Subtarget.h"
#include "TargetMachine.h"
#include "llvm/ADT/Twine.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFrameInfo.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/PassRegistry.h"
#include "llvm/Support/ErrorHandling.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/Target/TargetOptions.h"

using namespace llvm;

namespace {

bool hasEmptyFrame(const MachineFunction &MF, bool HasFP) {
  const MachineFrameInfo &MFI = MF.getFrameInfo();
  return MFI.getStackSize() == 0 && !MFI.adjustsStack() &&
         !MFI.hasVarSizedObjects() && MFI.getCalleeSavedInfo().empty() &&
         !HasFP;
}

class @ID@DelaySlotFiller : public MachineFunctionPass {
public:
  static char ID;

  @ID@DelaySlotFiller() : MachineFunctionPass(ID) {}

  StringRef getPassName() const override { return "@ID@ Delay Slot Filler"; }

  bool runOnMachineFunction(MachineFunction &MF) override {
    for (const MachineBasicBlock &MBB : MF) {
      for (const MachineInstr &MI : MBB) {
        if (MI.hasDelaySlot())
          reportFatalUsageError(
              "delay-slot filling is not implemented yet (unit 16)");
      }
    }
    return false;
  }
};

} // namespace

char @ID@DelaySlotFiller::ID = 0;

INITIALIZE_PASS(@ID@DelaySlotFiller, "@NAME@-delay-slot-filler",
                "@ID@ Delay Slot Filler", false, false)

FunctionPass *llvm::create@ID@DelaySlotFillerPass() {
  return new @ID@DelaySlotFiller();
}

bool @ID@FrameLowering::hasFPImpl(const MachineFunction &MF) const {
  return MF.getFrameInfo().hasVarSizedObjects() ||
         MF.getTarget().Options.DisableFramePointerElim(MF);
}

bool @ID@FrameLowering::hasReservedCallFrame(const MachineFunction &MF) const {
  return !hasFP(MF);
}

void @ID@FrameLowering::emitPrologue(MachineFunction &MF,
                                     MachineBasicBlock &MBB) const {
  if (hasEmptyFrame(MF, hasFP(MF)))
    return;
  reportFatalUsageError("frame prologue is not implemented yet (unit 16)");
}

void @ID@FrameLowering::emitEpilogue(MachineFunction &MF,
                                     MachineBasicBlock &MBB) const {
  if (hasEmptyFrame(MF, hasFP(MF)))
    return;
  reportFatalUsageError("frame epilogue is not implemented yet (unit 16)");
}

void @ID@FrameLowering::determineCalleeSaves(MachineFunction &MF,
                                             BitVector &SavedRegs,
                                             RegScavenger *RS) const {
  TargetFrameLowering::determineCalleeSaves(MF, SavedRegs, RS);
}

bool @ID@FrameLowering::spillCalleeSavedRegisters(
    MachineBasicBlock &MBB, MachineBasicBlock::iterator MI,
    ArrayRef<CalleeSavedInfo> CSI, const TargetRegisterInfo *TRI) const {
  return false;
}

bool @ID@FrameLowering::restoreCalleeSavedRegisters(
    MachineBasicBlock &MBB, MachineBasicBlock::iterator MI,
    MutableArrayRef<CalleeSavedInfo> CSI, const TargetRegisterInfo *TRI) const {
  return false;
}

MachineBasicBlock::iterator @ID@FrameLowering::eliminateCallFramePseudoInstr(
    MachineFunction &MF, MachineBasicBlock &MBB,
    MachineBasicBlock::iterator MI) const {
  reportFatalUsageError(
      "call frame pseudo elimination is not implemented yet (unit 16)");
}

StackOffset
@ID@FrameLowering::getFrameIndexReference(const MachineFunction &MF, int FI,
                                          Register &FrameReg) const {
  reportFatalUsageError(
      "frame index references are not implemented yet (unit 16)");
}

void @ID@FrameLowering::processFunctionBeforeFrameFinalized(
    MachineFunction &MF, RegScavenger *RS) const {}

bool @ID@RegisterInfo::eliminateFrameIndex(MachineBasicBlock::iterator II,
                                           int SPAdj, unsigned FIOperandNum,
                                           RegScavenger *RS) const {
  reportFatalUsageError(
      "frame index elimination is not implemented yet (unit 16)");
}

void @ID@InstrInfo::copyPhysReg(MachineBasicBlock &MBB,
                                MachineBasicBlock::iterator MBBI,
                                const DebugLoc &DL, Register DstReg,
                                Register SrcReg, bool KillSrc,
                                bool RenamableDest, bool RenamableSrc) const {
  reportFatalUsageError("physical register copy is not implemented yet "
                        "(unit 16)");
}

void @ID@InstrInfo::storeRegToStackSlot(MachineBasicBlock &MBB,
                                        MachineBasicBlock::iterator MBBI,
                                        Register SrcReg, bool IsKill,
                                        int FrameIndex,
                                        const TargetRegisterClass *RC,
                                        Register VReg,
                                        MachineInstr::MIFlag Flags) const {
  reportFatalUsageError("register spilling is not implemented yet (unit 16)");
}

void @ID@InstrInfo::loadRegFromStackSlot(MachineBasicBlock &MBB,
                                         MachineBasicBlock::iterator MBBI,
                                         Register DstReg, int FrameIndex,
                                         const TargetRegisterClass *RC,
                                         Register VReg, unsigned SubReg,
                                         MachineInstr::MIFlag Flags) const {
  reportFatalUsageError("register reloading is not implemented yet (unit 16)");
}

Register @ID@InstrInfo::isLoadFromStackSlot(const MachineInstr &MI,
                                            int &FrameIndex) const {
  return Register();
}

Register @ID@InstrInfo::isStoreToStackSlot(const MachineInstr &MI,
                                           int &FrameIndex) const {
  return Register();
}

bool @ID@InstrInfo::expandPostRAPseudo(MachineInstr &MI) const {
  if (!MI.isPseudo() || isGenericOpcode(MI.getOpcode()) || isFrameInstr(MI))
    return false;
  reportFatalUsageError(
      "post-RA pseudo expansion is not implemented yet (unit 16): " +
      Twine(getName(MI.getOpcode())));
}
