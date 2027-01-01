#include "InstrInfo.h"
#include "ABI.h"
#include "Idioms.h"
#include "Rules.h"
#include "Subtarget.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/MC/MCInst.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Target/TargetMachine.h"

#define GET_INSTRINFO_CTOR_DTOR
#include "@ID@GenInstrInfo.inc"

using namespace llvm;

static cl::opt<std::string>
    Again("@NAME@-test-again", cl::Hidden,
          cl::desc("How LLVM may calculate constants again, for a trial"));

bool llvm::@ID@::calculatesAgain(char Way) {
  return StringRef(Again).contains(Way);
}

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

/// Target.td marks what changes nothing besides its result, and depends only on its
/// operands. So here, those must always have the same value too. The rules choose the
/// instructions for an address in the frame only later, so none of them may change more.
bool @ID@InstrInfo::isReMaterializableImpl(const MachineInstr &MI) const {
  if (!@ID@::calculatesAgain('r'))
    return false;
  if (MI.getOpcode() == @ID@::P_FRAME_ADDR &&
      !@ID@::RuleSelector::additionsChangeNothingElse())
    return false;
  return none_of(MI.all_uses(),
                 [](const MachineOperand &MO) {
                   return MO.getReg().isVirtual();
                 }) &&
         TargetInstrInfo::isReMaterializableImpl(MI);
}

bool @ID@InstrInfo::isAsCheapAsAMove(const MachineInstr &MI) const {
  if (!@ID@::calculatesAgain('c') || !isTriviallyReMaterializable(MI))
    return false;
  if (MI.getOpcode() == @ID@::P_FRAME_ADDR)
    return @ID@::calculatesAgain('f');
  return @ID@::RuleSelector::isCheapConstant(MI.getOpcode());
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
