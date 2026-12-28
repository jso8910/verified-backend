// Finds, changes and measures the branches at the end of a block.
//
// A conditional branch stays one pseudo-instruction until BranchRelaxation has
// run. For LLVM its condition is the opcode, and then the operands except the
// block.

#include "Idioms.h"
#include "InstrInfo.h"
#include "MCTargetDesc/Forms.h"
#include "Rules.h"
#include "TargetMachine.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/PassRegistry.h"
#include "llvm/Support/ErrorHandling.h"

using namespace llvm;
using namespace llvm::@ID@;

bool @ID@InstrInfo::analyzeBranch(MachineBasicBlock &MBB,
                                  MachineBasicBlock *&TBB,
                                  MachineBasicBlock *&FBB,
                                  SmallVectorImpl<MachineOperand> &Cond,
                                  bool AllowModify) const {
  MachineInstr *Conditional = nullptr, *Jump = nullptr;
  for (MachineInstr &MI : MBB.terminators()) {
    if (MI.isDebugInstr())
      continue;
    if (Jump)
      return true;
    if (MI.getOpcode() == JUMP && MI.getOperand(0).isMBB())
      Jump = &MI;
    else if (MI.isConditionalBranch() && !Conditional)
      Conditional = &MI;
    else
      return true;
  }
  if (Conditional) {
    TBB = getBranchDestBlock(*Conditional);
    Cond.push_back(MachineOperand::CreateImm(Conditional->getOpcode()));
    append_range(Cond, drop_end(Conditional->explicit_operands()));
  }
  if (Jump)
    (Conditional ? FBB : TBB) = getBranchDestBlock(*Jump);
  return false;
}

unsigned @ID@InstrInfo::removeBranch(MachineBasicBlock &MBB,
                                     int *BytesRemoved) const {
  unsigned Count = 0;
  int Bytes = 0;
  for (MachineInstr &MI : make_early_inc_range(MBB.terminators())) {
    if (MI.isDebugInstr())
      continue;
    Bytes += getInstSizeInBytes(MI);
    MI.eraseFromParent();
    ++Count;
  }
  if (BytesRemoved)
    *BytesRemoved = Bytes;
  return Count;
}

unsigned @ID@InstrInfo::insertBranch(MachineBasicBlock &MBB,
                                     MachineBasicBlock *TBB,
                                     MachineBasicBlock *FBB,
                                     ArrayRef<MachineOperand> Cond,
                                     const DebugLoc &DL,
                                     int *BytesAdded) const {
  unsigned Count = 0;
  int Bytes = 0;
  auto Insert = [&](unsigned Opcode, ArrayRef<MachineOperand> Operands,
                    MachineBasicBlock *Target) {
    MachineInstr *MI =
        BuildMI(&MBB, DL, get(Opcode)).add(Operands).addMBB(Target);
    Bytes += getInstSizeInBytes(*MI);
    ++Count;
  };
  if (!Cond.empty())
    Insert(Cond[0].getImm(), Cond.drop_front(), TBB);
  if (Cond.empty() || FBB)
    Insert(JUMP, {}, Cond.empty() ? TBB : FBB);
  if (BytesAdded)
    *BytesAdded = Bytes;
  return Count;
}

bool @ID@InstrInfo::reverseBranchCondition(
    SmallVectorImpl<MachineOperand> &Cond) const {
  unsigned Opposite =
      RuleSelector::oppositeBranch(Cond[0].getImm(), drop_begin(Cond));
  if (Opposite)
    Cond[0].setImm(Opposite);
  return !Opposite;
}

bool @ID@InstrInfo::isBranchOffsetInRange(unsigned BranchOpc,
                                          int64_t BrOffset) const {
  if (BranchOpc != JUMP)
    return RuleSelector::reaches(BranchOpc, BrOffset);
  for (const IdiomStep &Step : idiomOf(JUMP)) {
    for (const FormOperand &Operand : formOf(Step.Opcode)->Operands)
      if (Step.Operands[Operand.position()].Kind == IdiomOperand::Argument)
        return Operand.reaches(BrOffset);
    BrOffset -= get(Step.Opcode).getSize();
  }
  llvm_unreachable("a jump has a target");
}

MachineBasicBlock *
@ID@InstrInfo::getBranchDestBlock(const MachineInstr &MI) const {
  return MI.getOperand(MI.getNumExplicitOperands() - 1).getMBB();
}

void @ID@InstrInfo::insertIndirectBranch(MachineBasicBlock &MBB,
                                         MachineBasicBlock &NewDestBB,
                                         MachineBasicBlock &RestoreBB,
                                         const DebugLoc &DL, int64_t BrOffset,
                                         RegScavenger *RS) const {
  reportFatalUsageError(
      "indirect branch insertion is not implemented yet (unit 17)");
}

namespace {

/// Replaces conditional branches by their instructions.
class @ID@ExpandBranches : public MachineFunctionPass {
public:
  static char ID;

  @ID@ExpandBranches() : MachineFunctionPass(ID) {}

  StringRef getPassName() const override { return "@ID@ Expand Branches"; }

  bool runOnMachineFunction(MachineFunction &MF) override {
    bool Changed = false;
    for (MachineBasicBlock &MBB : MF)
      for (MachineInstr &MI : make_early_inc_range(MBB.terminators()))
        Changed |= MI.isConditionalBranch() && RuleSelector::expand(MI);
    return Changed;
  }
};

} // namespace

char @ID@ExpandBranches::ID = 0;

INITIALIZE_PASS(@ID@ExpandBranches, "@NAME@-expand-branches",
                "@ID@ Expand Branches", false, false)

FunctionPass *llvm::create@ID@ExpandBranchesPass() {
  return new @ID@ExpandBranches();
}
