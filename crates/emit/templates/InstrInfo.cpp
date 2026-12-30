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
  if (MI.getOpcode() == @ID@::WORD) {
    // Several in a row are aligned if the first one is.
    bool IsFirst = MI.getPrevNode() && MI.getPrevNode()->getOpcode() != @ID@::WORD;
    return 4 + (IsFirst ? 4 - std::min(4u, @ID@::InstructionAlignment) : 0);
  }
  // Counts what @ID@AsmPrinter::emitInstruction writes.
  unsigned Size = @ID@::freeDelaySlots(MI) *
                  get(@ID@::nop().getOpcode()).getSize();
  MachineBasicBlock::const_instr_iterator I = MI.getIterator();
  do {
    Size += I->getDesc().getSize() + @ID@::RuleSelector::bytes(*I);
  } while (I++->isBundledWithSucc());
  return Size;
}

MCInst @ID@InstrInfo::getNop() const { return @ID@::nop(); }

bool @ID@InstrInfo::expandPostRAPseudo(MachineInstr &MI) const {
  // Branches.cpp expands these, after the last pass that changes them.
  return !MI.isConditionalBranch() && @ID@::RuleSelector::expand(MI);
}

std::pair<unsigned, unsigned>
@ID@InstrInfo::decomposeMachineOperandsTargetFlags(unsigned TF) const {
  return {TF, 0u};
}

ArrayRef<std::pair<unsigned, const char *>>
@ID@InstrInfo::getSerializableDirectMachineOperandTargetFlags() const {
  return @ID@::TargetFlagNames;
}
