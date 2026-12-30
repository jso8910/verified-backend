#ifndef LLVM_LIB_TARGET_@ID@_REGISTERINFO_H
#define LLVM_LIB_TARGET_@ID@_REGISTERINFO_H

#include "llvm/CodeGen/TargetRegisterInfo.h"

#define GET_REGINFO_HEADER
#include "@ID@GenRegisterInfo.inc"

namespace llvm {

namespace @ID@ {
/// The registers that can have values: all that are allocatable and not
/// reserved, or fewer if a hidden option for tests says so.
SmallVector<MCPhysReg, 32> valueRegisters(const MachineFunction &MF);
} // namespace @ID@

struct @ID@RegisterInfo : public @ID@GenRegisterInfo {
  @ID@RegisterInfo();

  const MCPhysReg *
  getCalleeSavedRegs(const MachineFunction *MF) const override;
  const uint32_t *getCallPreservedMask(const MachineFunction &MF,
                                       CallingConv::ID CC) const override;
  const uint32_t *getNoPreservedMask() const override;

  /// Leaves out what is not in valueRegisters.
  bool getRegAllocationHints(Register VirtReg, ArrayRef<MCPhysReg> Order,
                             SmallVectorImpl<MCPhysReg> &Hints,
                             const MachineFunction &MF, const VirtRegMap *VRM,
                             const LiveRegMatrix *Matrix) const override;

  BitVector getReservedRegs(const MachineFunction &MF) const override;

  // Implemented in FrameLowering.cpp.
  bool eliminateFrameIndex(MachineBasicBlock::iterator II, int SPAdj,
                           unsigned FIOperandNum,
                           RegScavenger *RS = nullptr) const override;

  Register getFrameRegister(const MachineFunction &MF) const override;

  const TargetRegisterClass *
  getPointerRegClass(unsigned Kind = 0) const override;

  bool requiresRegisterScavenging(const MachineFunction &MF) const override {
    return true;
  }

  bool requiresFrameIndexScavenging(const MachineFunction &MF) const override {
    return true;
  }
};

} // namespace llvm

#endif
