#ifndef LLVM_LIB_TARGET_@ID@_INSTRINFO_H
#define LLVM_LIB_TARGET_@ID@_INSTRINFO_H

#include "MCTargetDesc/MCTargetDesc.h"
#include "RegisterInfo.h"
#include "llvm/CodeGen/TargetInstrInfo.h"

#define GET_INSTRINFO_HEADER
#include "@ID@GenInstrInfo.inc"

namespace llvm {

namespace @ID@ {
/// For a trial: whether the hidden option has this letter. `r`: LLVM may calculate a
/// constant again. `c`: some are as cheap as a copy. `f`: addresses in the frame are too.
/// `l`: LLVM's Localizer runs. `k`: it leaves constants that need a load where they are.
/// `p`: constants of several instructions are one pseudo-instruction until registers are
/// chosen. `g`: Localizer repeats a symbol for at most two uses.
bool calculatesAgain(char Way);

/// The most bytes that a jump to any place takes, through a register. The code
/// that restores registers before its target takes at most as many again.
constexpr unsigned LongJumpSize = 64;

/// The registers whose value something from I on needs, after register
/// allocation. In FrameLowering.cpp.
LiveRegUnits liveRegisters(MachineBasicBlock &MBB,
                           MachineBasicBlock::iterator I);

/// The allocatable registers whose value nothing from I on needs, after register
/// allocation. In FrameLowering.cpp.
SmallVector<Register, 32> freeRegisters(MachineBasicBlock &MBB,
                                        MachineBasicBlock::iterator I);

/// Ends a block, which jumps somewhere, with the words that its instructions
/// load. In WordPlacement.cpp.
void appendWords(MachineBasicBlock &MBB);
} // namespace @ID@

class @ID@Subtarget;

class @ID@InstrInfo : public @ID@GenInstrInfo {
  const @ID@RegisterInfo RegInfo;

public:
  explicit @ID@InstrInfo(const @ID@Subtarget &STI);

  const @ID@RegisterInfo &getRegisterInfo() const { return RegInfo; }

  unsigned getInstSizeInBytes(const MachineInstr &MI) const override;
  MCInst getNop() const override;
  bool isAsCheapAsAMove(const MachineInstr &MI) const override;
  bool expandPostRAPseudo(MachineInstr &MI) const override;

  std::pair<unsigned, unsigned>
  decomposeMachineOperandsTargetFlags(unsigned TF) const override;
  ArrayRef<std::pair<unsigned, const char *>>
  getSerializableDirectMachineOperandTargetFlags() const override;

  // Implemented in FrameLowering.cpp.
  void copyPhysReg(MachineBasicBlock &MBB, MachineBasicBlock::iterator MBBI,
                   const DebugLoc &DL, Register DstReg, Register SrcReg,
                   bool KillSrc, bool RenamableDest = false,
                   bool RenamableSrc = false) const override;
  void storeRegToStackSlot(
      MachineBasicBlock &MBB, MachineBasicBlock::iterator MBBI, Register SrcReg,
      bool IsKill, int FrameIndex, const TargetRegisterClass *RC, Register VReg,
      MachineInstr::MIFlag Flags = MachineInstr::NoFlags) const override;
  void loadRegFromStackSlot(
      MachineBasicBlock &MBB, MachineBasicBlock::iterator MBBI, Register DstReg,
      int FrameIndex, const TargetRegisterClass *RC, Register VReg,
      unsigned SubReg = 0,
      MachineInstr::MIFlag Flags = MachineInstr::NoFlags) const override;
  using TargetInstrInfo::isLoadFromStackSlot;
  Register isLoadFromStackSlot(const MachineInstr &MI,
                               int &FrameIndex) const override;
  using TargetInstrInfo::isStoreToStackSlot;
  Register isStoreToStackSlot(const MachineInstr &MI,
                              int &FrameIndex) const override;

  // Implemented in Branches.cpp.
  bool analyzeBranch(MachineBasicBlock &MBB, MachineBasicBlock *&TBB,
                     MachineBasicBlock *&FBB,
                     SmallVectorImpl<MachineOperand> &Cond,
                     bool AllowModify = false) const override;
  unsigned removeBranch(MachineBasicBlock &MBB,
                        int *BytesRemoved = nullptr) const override;
  unsigned insertBranch(MachineBasicBlock &MBB, MachineBasicBlock *TBB,
                        MachineBasicBlock *FBB, ArrayRef<MachineOperand> Cond,
                        const DebugLoc &DL,
                        int *BytesAdded = nullptr) const override;
  bool
  reverseBranchCondition(SmallVectorImpl<MachineOperand> &Cond) const override;
  bool isBranchOffsetInRange(unsigned BranchOpc,
                             int64_t BrOffset) const override;
  MachineBasicBlock *getBranchDestBlock(const MachineInstr &MI) const override;
  void insertIndirectBranch(MachineBasicBlock &MBB,
                            MachineBasicBlock &NewDestBB,
                            MachineBasicBlock &RestoreBB, const DebugLoc &DL,
                            int64_t BrOffset = 0,
                            RegScavenger *RS = nullptr) const override;

protected:
  bool isReMaterializableImpl(const MachineInstr &MI) const override;
};

} // namespace llvm

#endif
