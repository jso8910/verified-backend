#include "TargetLowering.h"
#include "MCTargetDesc/InternalError.h"
#include "Rules.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/IR/DataLayout.h"
#include "llvm/IR/Instructions.h"

using namespace llvm;
using namespace llvm::@ID@;

bool @ID@TargetLowering::shouldLocalize(const MachineInstr &MI,
                                        const TargetTransformInfo *TTI) const {
  if (!TargetLowering::shouldLocalize(MI, TTI))
    return false;
  // The selector inserts nothing here.
  RuleSelector Selector(*const_cast<MachineBasicBlock *>(MI.getParent()),
                        const_cast<MachineInstr &>(MI), MI.getDebugLoc());
  if (MI.getOpcode() == TargetOpcode::G_GLOBAL_VALUE)
    return !Selector.isLoaded(Selector.target(MI.getOperand(1)));
  if (MI.getOpcode() != TargetOpcode::G_CONSTANT)
    return true;
  APInt Number = MI.getOperand(1).getCImm()->getValue();
  // The legalizer extends it like this, and then makes words of it.
  unsigned Bits = Number.getBitWidth(), Words = divideCeil(Bits, 32);
  Number = Bits % 8 == 0 ? Number.sext(32 * Words) : Number.zext(32 * Words);
  return none_of(seq(Words), [&](unsigned Word) {
    return Selector.isLoaded(
        Selector.constant(Number.extractBits(32, 32 * Word).getSExtValue()));
  });
}

bool @ID@TargetLowering::isLegalAddressingMode(const DataLayout &DL,
                                               const AddrMode &AM, Type *Ty,
                                               unsigned AS,
                                               Instruction *I) const {
  if (AM.BaseGV || AM.ScalableOffset)
    return false;
  // A register alone must be legal for every type, whatever the instructions can do.
  // CodeGenPrepare and LoopStrengthReduce rely on it: they stop at an assertion
  // otherwise, and without assertions, they can make a wrong program. It is also true:
  // other instructions can calculate every address into a register.
  if (AM.BaseOffs == 0 && AM.Scale == (AM.HasBaseReg ? 0 : 1))
    return true;
  // Without an instruction, the address is for both.
  bool ForLoad = !I || !isa<StoreInst>(I), ForStore = !I || !isa<LoadInst>(I);
  auto IsLegal = [&](unsigned Bytes, uint64_t Start) {
    int64_t Offset;
    if (AddOverflow(AM.BaseOffs, int64_t(Start), Offset) ||
        (testConditions().NoOffsets && Offset != 0))
      return false;
    auto IsLegalFor = [&](bool IsStore) {
      return processor::isLegalAddress(IsStore, Bytes, AM.HasBaseReg, AM.Scale,
                                       Offset);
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

namespace {

/// A P_SELECT, and how deep it is inside others. The first one has depth 1.
struct NestedSelect {
  MachineInstr *MI;
  unsigned Depth;
};

/// Replaces a P_SELECT by a branch. Its block goes to End if the comparison is true, and
/// otherwise through the empty block Else. Returns End. Calculating what the branch compares
/// can need others, which are added to New.
MachineBasicBlock *expandSelect(NestedSelect Select,
                                SmallVectorImpl<NestedSelect> &New) {
  MachineInstr &MI = *Select.MI;
  MachineBasicBlock *MBB = MI.getParent();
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
  Selector.setOrigin(Origin::of(MI));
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
  for (MachineInstr &Inserted :
       make_range(std::next(MachineBasicBlock::iterator(MI)), MBB->end()))
    if (Inserted.getOpcode() == P_SELECT)
      New.push_back({&Inserted, Select.Depth + 1});
  MI.eraseFromParent();
  return End;
}

/// So many inside each other are an error, and no endless loop (Q669 in docs/decisions.md).
///
/// Each one costs less than the one that needs it, by at least a branch and a copy: the cost of
/// the outer one contains its own branch and copy, and the cheapest way to calculate what it
/// compares. The search for the inner one is a new one, and finds a way that costs no more than
/// this part. So they end by themselves. So many levels need rules whose cheapest way for one
/// branch costs at least as much as so many branches and copies. We know of no such rules, but
/// nothing forbids them. The number of all P_SELECTs says less: a rewrite can need two
/// others, each of those two more, and so on.
///
/// An endless loop reaches this, because the newest one is always expanded first.
///
/// Two exceptions, where an inner one can cost more: after a limit of its steps or its depth,
/// the search takes the best way so far, or writes the operations one by one. And tests can
/// choose rules at random.
constexpr unsigned MostNestedSelects = 1000;

} // namespace

MachineBasicBlock *@ID@TargetLowering::EmitInstrWithCustomInserter(
    MachineInstr &MI, MachineBasicBlock *MBB) const {
  assert(MI.getOpcode() == P_SELECT && "no other instruction asks for this");
  StringRef Function = MBB->getParent()->getName();
  SmallVector<NestedSelect, 4> New;
  MachineBasicBlock *End = expandSelect({&MI, 1}, New);
  // LLVM goes on in End, so it does not see the new ones before it.
  while (!New.empty()) {
    NestedSelect Next = New.pop_back_val();
    if (Next.Depth > MostNestedSelects)
      internalError("selecting a value by a branch does not end", Function);
    expandSelect(Next, New);
  }
  return End;
}
