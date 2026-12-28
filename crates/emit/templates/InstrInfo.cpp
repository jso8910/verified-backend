#include "InstrInfo.h"
#include "ABI.h"
#include "Idioms.h"
#include "Rules.h"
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
  if (MI.isInlineAsm()) {
    const MachineFunction *MF = MI.getParent()->getParent();
    const char *AsmStr = MI.getOperand(0).getSymbolName();
    return getInlineAsmLength(AsmStr, MF->getTarget().getMCAsmInfo());
  }
  // Counts what @ID@AsmPrinter::emitInstruction writes.
  unsigned Size = @ID@::freeDelaySlots(MI) *
                  get(@ID@::nop().getOpcode()).getSize();
  MachineBasicBlock::const_instr_iterator I = MI.getIterator();
  do {
    Size += I->getDesc().getSize();
  } while (I++->isBundledWithSucc());
  return Size;
}

MCInst @ID@InstrInfo::getNop() const { return @ID@::nop(); }

bool @ID@InstrInfo::expandPostRAPseudo(MachineInstr &MI) const {
  return @ID@::RuleSelector::expand(MI);
}

std::pair<unsigned, unsigned>
@ID@InstrInfo::decomposeMachineOperandsTargetFlags(unsigned TF) const {
  return {TF, 0u};
}

ArrayRef<std::pair<unsigned, const char *>>
@ID@InstrInfo::getSerializableDirectMachineOperandTargetFlags() const {
  return @ID@::TargetFlagNames;
}
