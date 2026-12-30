#include "RegisterInfo.h"
#include "ABI.h"
#include "FrameLowering.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "Rules.h"
#include "llvm/ADT/BitVector.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetFrameLowering.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"

#define GET_REGINFO_TARGET_DESC
#include "@ID@GenRegisterInfo.inc"

using namespace llvm;

@ID@RegisterInfo::@ID@RegisterInfo()
    : @ID@GenRegisterInfo(@ID@::ReturnAddressReg, /*DwarfFlavour=*/0,
                          /*EHFlavour=*/0, /*PC=*/@ID@::ProgramCounter) {}

const MCPhysReg *
@ID@RegisterInfo::getCalleeSavedRegs(const MachineFunction *MF) const {
  return Saved_SaveList;
}

const uint32_t *
@ID@RegisterInfo::getCallPreservedMask(const MachineFunction &MF,
                                       CallingConv::ID CC) const {
  return CSR_RegMask;
}

const uint32_t *@ID@RegisterInfo::getNoPreservedMask() const {
  return CSR_NoRegs_RegMask;
}

SmallVector<MCPhysReg, 32>
llvm::@ID@::valueRegisters(const MachineFunction &MF) {
  SmallVector<MCPhysReg, 32> Registers;
  for (MCPhysReg Reg : @ID@::GPRRegClass)
    if (!MF.getRegInfo().isReserved(Reg))
      Registers.push_back(Reg);
  unsigned Limit = testConditions().Registers;
  if (Limit && Limit < Registers.size())
    Registers.truncate(Limit);
  return Registers;
}

bool @ID@RegisterInfo::getRegAllocationHints(
    Register VirtReg, ArrayRef<MCPhysReg> Order,
    SmallVectorImpl<MCPhysReg> &Hints, const MachineFunction &MF,
    const VirtRegMap *VRM, const LiveRegMatrix *Matrix) const {
  bool OnlyHints = TargetRegisterInfo::getRegAllocationHints(
      VirtReg, Order, Hints, MF, VRM, Matrix);
  if (!@ID@::testConditions().Registers)
    return OnlyHints;
  SmallVector<MCPhysReg, 32> Allowed = @ID@::valueRegisters(MF);
  erase_if(Hints, [&](MCPhysReg Reg) { return !is_contained(Allowed, Reg); });
  for (MCPhysReg Reg : Order)
    if (is_contained(Allowed, Reg) && !is_contained(Hints, Reg))
      Hints.push_back(Reg);
  // The register allocator then uses no others.
  return true;
}

BitVector
@ID@RegisterInfo::getReservedRegs(const MachineFunction &MF) const {
  BitVector Reserved(getNumRegs());
  for (MCPhysReg Reg : @ID@::ReservedRegs)
    markSuperRegs(Reserved, Reg);
  if (MF.getSubtarget().getFrameLowering()->hasFP(MF))
    markSuperRegs(Reserved, @ID@::FramePointer);
  assert(checkAllSuperRegsMarked(Reserved));
  return Reserved;
}

Register @ID@RegisterInfo::getFrameRegister(const MachineFunction &MF) const {
  return MF.getSubtarget().getFrameLowering()->hasFP(MF)
             ? @ID@::FramePointer
             : @ID@::StackPointer;
}

const TargetRegisterClass *
@ID@RegisterInfo::getPointerRegClass(unsigned Kind) const {
  return &@ID@::GPRRegClass;
}
