#include "Idioms.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineInstr.h"
#include <cassert>
#include <utility>

using namespace llvm;
using namespace llvm::@ID@;

namespace {
#include "Idioms.inc"
} // namespace

ArrayRef<IdiomStep> llvm::@ID@::idiomOf(unsigned Opcode) {
  for (const auto &[Pseudo, Steps] : Idioms)
    if (Pseudo == Opcode)
      return Steps;
  return {};
}

MCInst llvm::@ID@::build(const IdiomStep &Step, const MCOperand &Argument) {
  MCInst Inst;
  Inst.setOpcode(Step.Opcode);
  for (const IdiomOperand &Operand : Step.Operands) {
    switch (Operand.Kind) {
    case IdiomOperand::Register:
      Inst.addOperand(MCOperand::createReg(Operand.Value));
      break;
    case IdiomOperand::Immediate:
      Inst.addOperand(MCOperand::createImm(Operand.Value));
      break;
    case IdiomOperand::Argument:
      assert(Argument.isValid() && "nowhere to go");
      Inst.addOperand(Argument);
      break;
    }
  }
  return Inst;
}

MCInst llvm::@ID@::nop() { return build(Nop); }

unsigned llvm::@ID@::freeDelaySlots(const MachineInstr &MI) {
  unsigned Free = 0;
  MachineBasicBlock::const_instr_iterator I = MI.getIterator();
  do {
    // What follows an instruction in its bundle is in its delay slots.
    if (I->getDesc().hasDelaySlot())
      Free = I->getDesc().TSFlags & 3;
    else if (Free > 0 && !I->isMetaInstruction())
      --Free;
  } while (I++->isBundledWithSucc());
  return Free;
}
