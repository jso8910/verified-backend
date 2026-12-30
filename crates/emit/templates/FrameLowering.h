#ifndef LLVM_LIB_TARGET_@ID@_FRAMELOWERING_H
#define LLVM_LIB_TARGET_@ID@_FRAMELOWERING_H

// The stack frame, from higher to lower addresses:
//
// - what a call pushes, and registers with variadic arguments
// - callee-saved registers and the return address
// - local variables and spilled registers
// - slots for LLVM's register scavenger, if it may need them
// - arguments of calls, unless the size of the frame varies
//
// SP is below all of that. FP is equal to SP after the prologue, so that
// offsets from both are positive and small ones reach the scavenger's slots.
// Offsets of LLVM's stack objects start at SP before the call.

#include "ABI.h"
#include "Rules.h"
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
                            /*LocalAreaOffset=*/-@ID@::PushedBytes,
                            // Also in functions that call nothing.
                            /*TransAl=*/Align(@ID@::StackAlignment)),
        STI(STI) {}

  void emitPrologue(MachineFunction &MF, MachineBasicBlock &MBB) const override;
  void emitEpilogue(MachineFunction &MF, MachineBasicBlock &MBB) const override;
  void determineCalleeSaves(MachineFunction &MF, BitVector &SavedRegs,
                            RegScavenger *RS = nullptr) const override;
  bool hasReservedCallFrame(const MachineFunction &MF) const override;
  MachineBasicBlock::iterator
  eliminateCallFramePseudoInstr(MachineFunction &MF, MachineBasicBlock &MBB,
                                MachineBasicBlock::iterator MI) const override;
  bool allocateScavengingFrameIndexesNearIncomingSP(
      const MachineFunction &MF) const override {
    return false;
  }
  StackOffset getFrameIndexReference(const MachineFunction &MF, int FI,
                                     Register &FrameReg) const override;
  void processFunctionBeforeFrameFinalized(
      MachineFunction &MF, RegScavenger *RS = nullptr) const override;

  /// Loads or stores a register at the end of a block, after register
  /// allocation. Changes no other register in InUse, or none if that is empty.
  /// Returns false after an error about the program.
  bool accessSlot(MachineBasicBlock &MBB, const DebugLoc &DL, @ID@::RuleOp Op,
                  Register Reg, int FrameIndex,
                  const std::optional<LiveRegUnits> &InUse) const;
};

} // namespace llvm

#endif
