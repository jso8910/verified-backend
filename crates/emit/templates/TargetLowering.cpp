#include "TargetLowering.h"
#include "MCTargetDesc/InternalError.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/IR/DataLayout.h"
#include "llvm/IR/Instructions.h"

using namespace llvm;
using namespace llvm::@ID@;

bool @ID@TargetLowering::isLegalAddressingMode(const DataLayout &DL,
                                               const AddrMode &AM, Type *Ty,
                                               unsigned AS,
                                               Instruction *I) const {
  if (AM.BaseGV || AM.ScalableOffset)
    return false;
  // Without an instruction, the address is for both.
  bool ForLoad = !I || !isa<StoreInst>(I), ForStore = !I || !isa<LoadInst>(I);
  auto IsLegal = [&](unsigned Bytes, uint64_t Start) {
    auto IsLegalFor = [&](bool IsStore) {
      return processor::isLegalAddress(IsStore, Bytes, AM.HasBaseReg, AM.Scale,
                                       AM.BaseOffs + int64_t(Start));
    };
    return (!ForLoad || IsLegalFor(false)) && (!ForStore || IsLegalFor(true));
  };
  // Nobody knows how such a type will be accessed.
  if (!Ty->isSized() || !Ty->isSingleValueType() || isa<ScalableVectorType>(Ty))
    return IsLegal(1, 0) && IsLegal(2, 0) && IsLegal(4, 0);
  // A larger type needs several accesses. They can share the registers only if the
  // instruction can add the distance too.
  uint64_t Size = DL.getTypeStoreSize(Ty), Start = 0;
  for (unsigned Bytes : {4, 2, 1})
    for (; Size - Start >= Bytes; Start += Bytes)
      if (!IsLegal(Bytes, Start))
        return false;
  return true;
}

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
    internalError("no rule for a branch that selects a value", MF.getName());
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
