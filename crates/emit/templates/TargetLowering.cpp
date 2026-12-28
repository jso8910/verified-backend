#include "TargetLowering.h"
#include "Rules.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/Support/ErrorHandling.h"

using namespace llvm;
using namespace llvm::@ID@;

MachineBasicBlock *@ID@TargetLowering::EmitInstrWithCustomInserter(
    MachineInstr &MI, MachineBasicBlock *MBB) const {
  assert(MI.getOpcode() == P_SELECT && "no other instruction asks for this");
  // MBB branches to End if the comparison is true. Otherwise it goes there
  // through the empty block Else.
  MachineFunction &MF = *MBB->getParent();
  MachineBasicBlock *Else = MF.CreateMachineBasicBlock(MBB->getBasicBlock());
  MachineBasicBlock *End = MF.CreateMachineBasicBlock(MBB->getBasicBlock());
  MF.insert(std::next(MBB->getIterator()), End);
  MF.insert(End->getIterator(), Else);
  End->splice(End->end(), MBB, std::next(MI.getIterator()), MBB->end());
  End->transferSuccessorsAndUpdatePHIs(MBB);
  MBB->addSuccessor(End);
  MBB->addSuccessor(Else);
  Else->addSuccessor(End);

  RuleSelector Selector(*MBB, MBB->end(), MI.getDebugLoc());
  auto Compared = [&](unsigned Index) {
    const MachineOperand &Operand = MI.getOperand(Index);
    return Operand.isImm() ? Selector.constant(Operand.getImm())
                           : Selector.value(Operand.getReg());
  };
  auto Comparison = RuleOp(MI.getOperand(1).getImm());
  if (!Selector.branch(
          Selector.operation(Comparison, {Compared(4), Compared(5)}), *End,
          *Else))
    reportFatalUsageError("no rule for a branch that selects a value");
  BuildMI(*End, End->begin(), MI.getDebugLoc(),
          MF.getSubtarget().getInstrInfo()->get(TargetOpcode::PHI),
          MI.getOperand(0).getReg())
      .addReg(MI.getOperand(2).getReg())
      .addMBB(MBB)
      .addReg(MI.getOperand(3).getReg())
      .addMBB(Else);
  MI.eraseFromParent();
  return End;
}
