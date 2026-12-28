#include "InstrInfo.h"
#include "ABI.h"
#include "Subtarget.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/MC/MCInst.h"
#include "llvm/Target/TargetMachine.h"

#define GET_INSTRINFO_CTOR_DTOR
#include "@ID@GenInstrInfo.inc"

using namespace llvm;

@ID@InstrInfo::@ID@InstrInfo(const @ID@Subtarget &STI)
    : @ID@GenInstrInfo(STI, RegInfo, @ID@::ADJCALLSTACKDOWN,
                       @ID@::ADJCALLSTACKUP) {}

unsigned @ID@InstrInfo::getInstSizeInBytes(const MachineInstr &MI) const {
  if (MI.isMetaInstruction() || MI.isTransient())
    return 0;
  if (MI.isBundle())
    return getInstBundleSize(MI);
  if (MI.isInlineAsm()) {
    const MachineFunction *MF = MI.getParent()->getParent();
    const char *AsmStr = MI.getOperand(0).getSymbolName();
    return getInlineAsmLength(AsmStr, MF->getTarget().getMCAsmInfo());
  }
  unsigned Size = MI.getDesc().getSize();
  // Branches are placed before the delay slots are filled. An instruction in a
  // delay slot is in the same bundle.
  if (MI.getDesc().hasDelaySlot() && !MI.isBundledWithSucc())
    Size += @ID@::DelaySlots * get(@ID@::NopOpcode).getSize();
  return Size;
}

MCInst @ID@InstrInfo::getNop() const {
  MCInst Inst;
  Inst.setOpcode(@ID@::NopOpcode);
  for (const @ID@::NopOperand &Op : @ID@::NopOperands) {
    Inst.addOperand(Op.IsReg
                        ? MCOperand::createReg(static_cast<unsigned>(Op.Value))
                        : MCOperand::createImm(Op.Value));
  }
  return Inst;
}

std::pair<unsigned, unsigned>
@ID@InstrInfo::decomposeMachineOperandsTargetFlags(unsigned TF) const {
  return {TF, 0u};
}

ArrayRef<std::pair<unsigned, const char *>>
@ID@InstrInfo::getSerializableDirectMachineOperandTargetFlags() const {
  return @ID@::TargetFlagNames;
}
