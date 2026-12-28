#ifndef LLVM_LIB_TARGET_@ID@_FRAMELOWERING_H
#define LLVM_LIB_TARGET_@ID@_FRAMELOWERING_H

#include "ABI.h"
#include "llvm/CodeGen/TargetFrameLowering.h"

namespace llvm {

class @ID@Subtarget;

class @ID@FrameLowering : public TargetFrameLowering {
protected:
  const @ID@Subtarget &STI;

  bool hasFPImpl(const MachineFunction &MF) const override;

public:
  explicit @ID@FrameLowering(const @ID@Subtarget &STI)
      : TargetFrameLowering(StackGrowsDown, Align(@ID@::StackAlignment),
                            /*LocalAreaOffset=*/0),
        STI(STI) {}

  // Implemented in FrameLowering.cpp (unit 16).
  void emitPrologue(MachineFunction &MF, MachineBasicBlock &MBB) const override;
  void emitEpilogue(MachineFunction &MF, MachineBasicBlock &MBB) const override;
  void determineCalleeSaves(MachineFunction &MF, BitVector &SavedRegs,
                            RegScavenger *RS = nullptr) const override;
  bool spillCalleeSavedRegisters(MachineBasicBlock &MBB,
                                 MachineBasicBlock::iterator MI,
                                 ArrayRef<CalleeSavedInfo> CSI,
                                 const TargetRegisterInfo *TRI) const override;
  bool
  restoreCalleeSavedRegisters(MachineBasicBlock &MBB,
                              MachineBasicBlock::iterator MI,
                              MutableArrayRef<CalleeSavedInfo> CSI,
                              const TargetRegisterInfo *TRI) const override;
  bool hasReservedCallFrame(const MachineFunction &MF) const override;
  MachineBasicBlock::iterator
  eliminateCallFramePseudoInstr(MachineFunction &MF, MachineBasicBlock &MBB,
                                MachineBasicBlock::iterator MI) const override;
  StackOffset getFrameIndexReference(const MachineFunction &MF, int FI,
                                     Register &FrameReg) const override;
  void processFunctionBeforeFrameFinalized(
      MachineFunction &MF, RegScavenger *RS = nullptr) const override;
};

} // namespace llvm

#endif
