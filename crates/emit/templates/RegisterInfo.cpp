#include "RegisterInfo.h"
#include "ABI.h"
#include "FrameLowering.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "llvm/ADT/BitVector.h"
#include "llvm/CodeGen/MachineFunction.h"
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
