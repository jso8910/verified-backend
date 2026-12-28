#include "RegisterBankInfo.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "RegisterInfo.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"

#define GET_TARGET_REGBANK_IMPL
#include "@ID@GenRegisterBank.inc"

using namespace llvm;

namespace {

const RegisterBankInfo::PartialMapping GPRPartMapping(0, 32, @ID@::GPRRegBank);
const RegisterBankInfo::ValueMapping GPRValueMapping(&GPRPartMapping, 1);

} // namespace

@ID@RegisterBankInfo::@ID@RegisterBankInfo(const TargetRegisterInfo &TRI)
    : @ID@GenRegisterBankInfo() {}

const RegisterBank &
@ID@RegisterBankInfo::getRegBankFromRegClass(const TargetRegisterClass &RC,
                                             LLT Ty) const {
  return getRegBank(@ID@::GPRRegBankID);
}

const RegisterBankInfo::InstructionMapping &
@ID@RegisterBankInfo::getInstrMapping(const MachineInstr &MI) const {
  unsigned Opc = MI.getOpcode();

  if (!isPreISelGenericOpcode(Opc) || Opc == TargetOpcode::G_PHI) {
    const InstructionMapping &Mapping = getInstrMappingImpl(MI);
    if (Mapping.isValid())
      return Mapping;
  }

  unsigned NumOperands = MI.getNumOperands();

  const MachineRegisterInfo &MRI = MI.getParent()->getParent()->getRegInfo();
  SmallVector<const ValueMapping *, 8> OpdsMapping(NumOperands, nullptr);
  for (unsigned Idx = 0; Idx < NumOperands; ++Idx) {
    const MachineOperand &MO = MI.getOperand(Idx);
    if (!MO.isReg() || !MO.getReg())
      continue;
    LLT Ty = MRI.getType(MO.getReg());
    if (!Ty.isValid())
      continue;
    if (Ty.isVector() || Ty.getSizeInBits().getFixedValue() > 32)
      return getInvalidInstructionMapping();
    OpdsMapping[Idx] = &GPRValueMapping;
  }

  return getInstructionMapping(DefaultMappingID, /*Cost=*/1,
                               getOperandsMapping(OpdsMapping), NumOperands);
}
