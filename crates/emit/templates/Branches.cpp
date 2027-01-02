// Finds, changes and measures the branches at the end of a block.
//
// A conditional branch stays one pseudo-instruction until BranchRelaxation has
// run. For LLVM its condition is the opcode, and then the operands except the
// block. If instructions are marked, the mark comes last.

#include "FrameLowering.h"
#include "Idioms.h"
#include "InstrInfo.h"
#include "MachineFunctionInfo.h"
#include "Subtarget.h"
#include "MCTargetDesc/Forms.h"
#include "MCTargetDesc/InternalError.h"
#include "Marks.h"
#include "Rules.h"
#include "TargetMachine.h"
#include "Unsupported.h"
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
  auto IsJump = [](const MachineInstr &MI) {
    return MI.getOpcode() == JUMP && MI.getOperand(0).isMBB();
  };
  // Nothing runs after a jump. LLVM's branch folding can add a second jump to a
  // block that already jumps to the next one, and leaves it to the target to
  // delete it. With two jumps to a block out of reach, BranchRelaxation crashes.
  if (AllowModify)
    if (auto First = find_if(MBB.terminators(), IsJump); First != MBB.end())
      MBB.erase(std::next(First), MBB.end());

  MachineInstr *Conditional = nullptr, *Jump = nullptr;
  for (MachineInstr &MI : MBB.terminators()) {
    if (MI.isDebugInstr())
      continue;
    if (Jump)
      return true;
    if (IsJump(MI))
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
    // LLVM only hands this on to insertBranch.
    if (const MDNode *Mark = markOf(*Conditional))
      Cond.push_back(MachineOperand::CreateMetadata(Mark));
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
  MDNode *Mark = nullptr;
  if (!Cond.empty() && Cond.back().isMetadata()) {
    Mark = const_cast<MDNode *>(Cond.back().getMetadata());
    Cond = Cond.drop_back();
  }
  unsigned Count = 0;
  int Bytes = 0;
  auto Insert = [&](unsigned Opcode, ArrayRef<MachineOperand> Operands,
                    MachineBasicBlock *Target) {
    MachineInstr *MI =
        BuildMI(&MBB, DL, get(Opcode)).add(Operands).addMBB(Target);
    if (MI->isConditionalBranch()) {
      RuleSelector::markUnread(*MI);
      // The name of the rule in it can be wrong now, but only the root is read again.
      if (Mark)
        MI->setPCSections(*MBB.getParent(), Mark);
    }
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
  return !RuleSelector::oppositeBranch(*this, Cond);
}

bool @ID@InstrInfo::isBranchOffsetInRange(unsigned BranchOpc,
                                          int64_t BrOffset) const {
  if (unsigned Reach = testConditions().Reach;
      Reach && std::abs(BrOffset) > Reach)
    return false;
  ArrayRef<IdiomStep> Idiom = idiomOf(BranchOpc);
  if (Idiom.empty())
    return RuleSelector::reaches(BranchOpc, BrOffset);
  for (const IdiomStep &Step : Idiom) {
    for (const FormOperand &Operand : formOf(Step.Opcode)->Operands)
      if (Step.Operands[Operand.position()].Kind == IdiomOperand::Argument)
        return Operand.reaches(BrOffset);
    BrOffset -= get(Step.Opcode).getSize();
  }
  llvm_unreachable("a jump or call has a target");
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
  MachineFunction &MF = *MBB.getParent();
  // The block can end between the instructions of a rule, where flags are in use.
  std::optional<LiveRegUnits> InUse;
  if (MF.getRegInfo().tracksLiveness())
    InUse = liveRegisters(MBB, MBB.end());
  const TargetRegisterClass &AddressClass =
      *getRegClass(get(JUMP_REGISTER), /*OpNum=*/0);
  auto CanHaveAddress = [&](Register Reg) {
    return AddressClass.contains(Reg);
  };
  // Uses the first of these registers that the jump can name for the address, and
  // perhaps the others.
  auto JumpThrough = [&](SmallVector<Register, 32> Registers,
                         MachineBasicBlock &Target) {
    auto *First = find_if(Registers, CanHaveAddress);
    if (First == Registers.end())
      return false;
    std::swap(*First, Registers.front());
    MachineInstr *Last = MBB.empty() ? nullptr : &MBB.back();
    MachineOperand Address = MachineOperand::CreateMBB(&Target);
    RuleSelector Selector(MBB, MBB.end(), DL);
    Selector.useOnly(ArrayRef(Registers).drop_front());
    Selector.setOrigin(Origin(Purpose::LongJump));
    Selector.useAfterExpansion(InUse);
    if (!Selector.select(Selector.target(Address, /*IsAddress=*/true),
                         Registers[0])) {
      MBB.erase(Last ? std::next(Last->getIterator()) : MBB.begin(), MBB.end());
      return false;
    }
    Target.setLabelMustBeEmitted();
    BuildMI(&MBB, DL, get(JUMP_REGISTER)).addReg(Registers[0]);
    appendWords(MBB);
    return true;
  };
  SmallVector<Register, 32> Free = freeRegisters(MBB, MBB.end());
  if (JumpThrough(Free, NewDestBB))
    return;

  constexpr StringLiteral NoAddress =
      "no rule can load the address of a long jump with two registers and "
      "without changing others";
  // Borrow some, and restore them right before the destination. The frame
  // pointer can be the base of the slots.
  auto &Info = *MF.getInfo<@ID@MachineFunctionInfo>();
  ArrayRef<int> Slots = Info.JumpSlots;
  const auto &Frame = *MF.getSubtarget<@ID@Subtarget>().getFrameLowering();
  SmallVector<Register, 32> Borrowed;
  for (MCPhysReg Reg : GPRRegClass)
    if (!MF.getRegInfo().isReserved(Reg))
      Borrowed.push_back(Reg);
  // The address needs one that the jump can name. Any other is good enough besides.
  if (auto *First = find_if(Borrowed, CanHaveAddress); First != Borrowed.end())
    std::rotate(Borrowed.begin(), First, std::next(First));
  Borrowed.truncate(std::min(Borrowed.size(), Slots.size()));

  // LLVM puts each RestoreBB right before the destination. If they are together
  // longer than a jump reaches, the jump at the end of one gets here too. Its own
  // RestoreBB would push others out of reach, and so on without an end. LLVM gave
  // this jump a new block, whose only predecessor is the old one.
  if (!Info.GaveUpLongJumps && MBB.pred_size() == 1 &&
      Info.RestoreBlocks.contains(*MBB.pred_begin())) {
    Info.GaveUpLongJumps = true;
    reportUnsupported(MF.getFunction(),
                      "too many long jumps have the same target");
  }
  // After the error, nobody sees the code. Without a RestoreBB, LLVM ends.
  if (Info.GaveUpLongJumps) {
    if (!JumpThrough(Borrowed, NewDestBB))
      internalError(NoAddress, MF.getName());
    return;
  }
  Info.RestoreBlocks.insert(&RestoreBB);
  for (auto [Reg, Slot] : zip(Borrowed, Slots)) {
    // A free one can be of no use for the address alone. It may have no value, and
    // LLVM does not allow an instruction to store that.
    if (Info.GaveUpLongJumps || is_contained(Free, Reg))
      continue;
    Info.GaveUpLongJumps =
        !Frame.accessSlot(MBB, DL, RuleOp::Store32, Reg, Slot, InUse) ||
        !Frame.accessSlot(RestoreBB, DL, RuleOp::Load32, Reg, Slot, InUse);
  }
  // LLVM deletes RestoreBB if it is empty.
  if (!JumpThrough(Borrowed, RestoreBB.empty() ? NewDestBB : RestoreBB))
    internalError(NoAddress, MF.getName());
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
