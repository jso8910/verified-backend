#include "InstructionSelector.h"
#include "ABI.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "RegisterBankInfo.h"
#include "RegisterInfo.h"
#include "Rules.h"
#include "llvm/CodeGen/GlobalISel/GenericMachineInstrs.h"
#include "llvm/CodeGen/GlobalISel/MIPatternMatch.h"
#include "llvm/CodeGen/GlobalISel/Utils.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/IR/InstrTypes.h"
#include "llvm/Support/ErrorHandling.h"
#include <optional>
#include <utility>

using namespace llvm;
using namespace llvm::@ID@;
using namespace llvm::MIPatternMatch;

namespace {

/// How many operations deep the trees for rules are. Patterns are smaller.
constexpr unsigned MaxDepth = 4;

RuleOp comparisonOf(CmpInst::Predicate Predicate) {
  switch (Predicate) {
  case CmpInst::ICMP_EQ:
    return RuleOp::Eq;
  case CmpInst::ICMP_NE:
    return RuleOp::Ne;
  case CmpInst::ICMP_ULT:
    return RuleOp::Ltu;
  case CmpInst::ICMP_ULE:
    return RuleOp::Leu;
  case CmpInst::ICMP_UGT:
    return RuleOp::Gtu;
  case CmpInst::ICMP_UGE:
    return RuleOp::Geu;
  case CmpInst::ICMP_SLT:
    return RuleOp::Lts;
  case CmpInst::ICMP_SLE:
    return RuleOp::Les;
  case CmpInst::ICMP_SGT:
    return RuleOp::Gts;
  case CmpInst::ICMP_SGE:
    return RuleOp::Ges;
  default:
    llvm_unreachable("not an integer comparison");
  }
}

/// An access by its size: as a rule's operation, and to the stack frame.
struct Access {
  RuleOp Op;
  unsigned FrameOpcode;
};

Access accessOf(const GLoadStore &MI) {
  bool IsStore = isa<GStore>(MI), IsSigned = isa<GSExtLoad>(MI);
  switch (MI.getMemSizeInBits().getValue()) {
  case 8:
    return IsStore    ? Access{RuleOp::Store8, P_FRAME_STORE8}
           : IsSigned ? Access{RuleOp::Load8s, P_FRAME_LOAD8S}
                      : Access{RuleOp::Load8u, P_FRAME_LOAD8U};
  case 16:
    return IsStore    ? Access{RuleOp::Store16, P_FRAME_STORE16}
           : IsSigned ? Access{RuleOp::Load16s, P_FRAME_LOAD16S}
                      : Access{RuleOp::Load16u, P_FRAME_LOAD16U};
  case 32:
    return IsStore ? Access{RuleOp::Store32, P_FRAME_STORE32}
                   : Access{RuleOp::Load32, P_FRAME_LOAD32};
  }
  llvm_unreachable("not legal");
}

/// Chooses rules for the operations that the legalizer leaves.
class @ID@InstructionSelector : public InstructionSelector {
  using Node = RuleSelector::Node;

  const @ID@RegisterBankInfo &RBI;

public:
  explicit @ID@InstructionSelector(const @ID@RegisterBankInfo &RBI)
      : RBI(RBI) {}

  /// For selectors that TableGen writes.
  void setupGeneratedPerFunctionState(MachineFunction &) override {}

  bool select(MachineInstr &MI) override;

private:
  bool becomes(MachineInstr &MI, unsigned Opcode);
  bool selectAccess(GLoadStore &MI, RuleSelector &Selector);
  bool selectBranch(MachineInstr &MI);
  bool selectCopy(MachineInstr &MI);
  /// The stack object and the offset in it, if Reg is such an address.
  std::optional<std::pair<int, int64_t>> frameAddress(Register Reg) const;

  /// The operations that calculate Reg. Their instructions stay where they are
  /// if something else needs them.
  Node tree(RuleSelector &Selector, Register Reg, unsigned Depth = MaxDepth);
  /// The same for the result of MI. Returns nothing if no rule can do that.
  Node operation(RuleSelector &Selector, MachineInstr &MI, unsigned Depth,
                 Register Reg = Register());
  /// The comparison that is true if Reg is not 0.
  Node condition(RuleSelector &Selector, Register Reg);
};

} // namespace

/// Changes MI into an instruction that later passes know. GPR has no stack
/// pointer, and code is only correct because of that: LLVM's coalescer could
/// otherwise put it into a rule's instruction in place of a copy, without
/// checking which registers that instruction overwrites early.
bool @ID@InstructionSelector::becomes(MachineInstr &MI, unsigned Opcode) {
  MachineRegisterInfo &MRI = MF->getRegInfo();
  MI.setDesc(MF->getSubtarget().getInstrInfo()->get(Opcode));
  return all_of(MI.operands(), [&](const MachineOperand &Operand) {
    return !Operand.isReg() || !Operand.getReg().isVirtual() ||
           RBI.constrainGenericRegister(Operand.getReg(), GPRRegClass, MRI);
  });
}

RuleSelector::Node @ID@InstructionSelector::tree(RuleSelector &Selector,
                                                 Register Reg,
                                                 unsigned Depth) {
  const MachineRegisterInfo &MRI = MF->getRegInfo();
  if (Depth > 0)
    if (MachineInstr *MI = getDefIgnoringCopies(Reg, MRI))
      if (Node N = operation(Selector, *MI, Depth - 1, MI->getOperand(0).getReg()))
        return N;
  return Selector.value(getSrcRegIgnoringCopies(Reg, MRI));
}

RuleSelector::Node
@ID@InstructionSelector::operation(RuleSelector &Selector, MachineInstr &MI,
                                   unsigned Depth, Register Reg) {
  auto Operand = [&](unsigned Index) {
    return tree(Selector, MI.getOperand(Index).getReg(), Depth);
  };
  switch (MI.getOpcode()) {
  case TargetOpcode::G_CONSTANT:
    return Selector.constant(MI.getOperand(1).getCImm()->getSExtValue(), Reg);
  // LLVM lets each use of an undefined value read something else, but a proof
  // gives the operand of a rule one value. No later pass makes new undefined
  // values where code runs: docs/instruction-selection.md says why.
  // TODO: Check whether this is still needed with an LLVM that has FREEZE.
  case TargetOpcode::G_IMPLICIT_DEF:
    return Selector.constant(0, Reg);
  case TargetOpcode::G_PTRTOINT:
  case TargetOpcode::G_INTTOPTR:
    return Operand(1);
  case TargetOpcode::G_ICMP: {
    auto Predicate = CmpInst::Predicate(MI.getOperand(1).getPredicate());
    return Selector.operation(comparisonOf(Predicate), {Operand(2), Operand(3)},
                              {}, Reg);
  }
  case TargetOpcode::G_SELECT:
    return Selector.operation(
        RuleOp::Select,
        {condition(Selector, MI.getOperand(1).getReg()), Operand(2), Operand(3)},
        {}, Reg);
  case TargetOpcode::G_SEXT_INREG: {
    int64_t Bits = MI.getOperand(2).getImm();
    if (Bits == 8 || Bits == 16)
      return Selector.operation(Bits == 8 ? RuleOp::Sext8 : RuleOp::Sext16,
                                Operand(1), {}, Reg);
    Node Shift = Selector.constant(32 - Bits);
    return Selector.operation(
        RuleOp::Shrs,
        {Selector.operation(RuleOp::Shl, {Operand(1), Shift}), Shift}, {}, Reg);
  }
  case TargetOpcode::G_AND: {
    // A comparison is 0 or 1 already.
    const MachineRegisterInfo &MRI = MF->getRegInfo();
    if (getIConstantVRegSExtVal(MI.getOperand(2).getReg(), MRI) == 1)
      if (auto *Compare = getOpcodeDef<GICmp>(MI.getOperand(1).getReg(), MRI))
        return operation(Selector, *Compare, Depth, Compare->getReg(0));
    break;
  }
  }
  std::optional<RuleOp> Op = operationOf(MI.getOpcode());
  if (!Op)
    return nullptr;
  SmallVector<Node, 3> Operands;
  for (unsigned Index = 1; Index < MI.getNumOperands(); ++Index)
    Operands.push_back(Operand(Index));
  return Selector.operation(*Op, Operands, {}, Reg);
}

RuleSelector::Node
@ID@InstructionSelector::condition(RuleSelector &Selector, Register Reg) {
  Node N = tree(Selector, Reg);
  if (N->Kind == SelectNode::Operation && isComparison(N->Op))
    return N;
  return Selector.operation(RuleOp::Ne, {N, Selector.constant(0)});
}

std::optional<std::pair<int, int64_t>>
@ID@InstructionSelector::frameAddress(Register Reg) const {
  const MachineRegisterInfo &MRI = MF->getRegInfo();
  int64_t Offset = 0;
  for (;;) {
    MachineInstr *MI = getDefIgnoringCopies(Reg, MRI);
    if (!MI)
      return std::nullopt;
    if (MI->getOpcode() == TargetOpcode::G_FRAME_INDEX)
      return std::pair(MI->getOperand(1).getIndex(), Offset);
    std::optional<int64_t> Distance;
    if (MI->getOpcode() == TargetOpcode::G_PTR_ADD)
      Distance = getIConstantVRegSExtVal(MI->getOperand(2).getReg(), MRI);
    if (!Distance)
      return std::nullopt;
    Offset += *Distance;
    Reg = MI->getOperand(1).getReg();
  }
}

bool @ID@InstructionSelector::selectAccess(GLoadStore &MI,
                                           RuleSelector &Selector) {
  Register Value = MI.getReg(0);
  auto [Op, FrameOpcode] = accessOf(MI);
  if (auto Place = frameAddress(MI.getPointerReg())) {
    const TargetInstrInfo &TII = *MF->getSubtarget().getInstrInfo();
    BuildMI(*MI.getParent(), MI, MI.getDebugLoc(), TII.get(FrameOpcode))
        .addReg(Value, isa<GStore>(MI) ? RegState() : RegState::Define)
        .addFrameIndex(Place->first)
        .addImm(Place->second)
        .cloneMemRefs(MI);
    return RBI.constrainGenericRegister(Value, GPRRegClass, MF->getRegInfo());
  }
  Node Address = tree(Selector, MI.getPointerReg());
  if (isa<GStore>(MI))
    return Selector.select(Selector.operation(
        Op, {Address, tree(Selector, Value)}, &MI.getMMO()));
  return Selector.select(Selector.operation(Op, Address, &MI.getMMO()), Value);
}

bool @ID@InstructionSelector::selectBranch(MachineInstr &MI) {
  MachineBasicBlock &MBB = *MI.getParent();
  // What follows has been selected already.
  MachineBasicBlock *Otherwise = MBB.getNextNode();
  if (MachineInstr *Jump = MI.getNextNode()) {
    Otherwise = Jump->getOperand(0).getMBB();
    Jump->eraseFromParent();
  }
  RuleSelector Selector(MBB, MBB.end(), MI.getDebugLoc());
  return Selector.branch(condition(Selector, MI.getOperand(0).getReg()),
                         *MI.getOperand(1).getMBB(), *Otherwise);
}

/// LLVM may choose any register for a copy that is left to it, but perhaps no
/// instruction can copy SP to or from each of them. The instruction of a rule
/// limits the choice.
bool @ID@InstructionSelector::selectCopy(MachineInstr &MI) {
  Register To = MI.getOperand(0).getReg();
  Register From = MI.getOperand(1).getReg();
  if (To != StackPointer && From != StackPointer)
    return becomes(MI, TargetOpcode::COPY);
  // Classes of operands can have SP, but a value must never be there.
  for (Register Reg : {To, From})
    if (Reg.isVirtual() &&
        !RBI.constrainGenericRegister(Reg, GPRRegClass, MF->getRegInfo()))
      return false;
  RuleSelector Selector(*MI.getParent(), MI, MI.getDebugLoc());
  if (!Selector.select(Selector.value(From), To))
    return false;
  MI.eraseFromParent();
  return true;
}

bool @ID@InstructionSelector::select(MachineInstr &MI) {
  if (MI.isCopy())
    return selectCopy(MI);
  if (!isPreISelGenericOpcode(MI.getOpcode()))
    return true;

  RuleSelector Selector(*MI.getParent(), MI, MI.getDebugLoc());
  bool Done = false;
  switch (MI.getOpcode()) {
  case TargetOpcode::G_PHI:
    return becomes(MI, TargetOpcode::PHI);
  // The copy holds one value for all uses, also if LLVM calls the operand
  // poison, as after a shift by 40: an instruction has written some number to
  // its register. Rules never look through this to calculate it again.
  case TargetOpcode::G_FREEZE:
  case TargetOpcode::G_CONSTANT_FOLD_BARRIER:
  case TargetOpcode::G_PTRTOINT:
  case TargetOpcode::G_INTTOPTR:
    return becomes(MI, TargetOpcode::COPY);
  case TargetOpcode::G_BR:
    return becomes(MI, JUMP);
  case TargetOpcode::G_BRINDIRECT: {
    const TargetSubtargetInfo &STI = MF->getSubtarget();
    MI.setDesc(STI.getInstrInfo()->get(JUMP_REGISTER));
    // The jump may name only some registers. If the address must be in another one
    // for its other uses, this copies it.
    constrainSelectedInstRegOperands(MI, *STI.getInstrInfo(),
                                     *STI.getRegisterInfo(), RBI);
    return true;
  }
  case TargetOpcode::G_BRCOND:
    Done = selectBranch(MI);
    break;
  case TargetOpcode::G_GLOBAL_VALUE:
  case TargetOpcode::G_BLOCK_ADDR:
  case TargetOpcode::G_JUMP_TABLE:
  case TargetOpcode::G_CONSTANT_POOL:
    Done = Selector.select(Selector.target(MI.getOperand(1)),
                           MI.getOperand(0).getReg());
    break;
  case TargetOpcode::G_LOAD:
  case TargetOpcode::G_SEXTLOAD:
  case TargetOpcode::G_ZEXTLOAD:
  case TargetOpcode::G_STORE:
    Done = selectAccess(cast<GLoadStore>(MI), Selector);
    break;
  default: {
    Register Result = MI.getOperand(0).getReg();
    if (auto Place = frameAddress(Result)) {
      const TargetInstrInfo &TII = *MF->getSubtarget().getInstrInfo();
      BuildMI(*MI.getParent(), MI, MI.getDebugLoc(), TII.get(P_FRAME_ADDR),
              Result)
          .addFrameIndex(Place->first)
          .addImm(Place->second);
      Done =
          RBI.constrainGenericRegister(Result, GPRRegClass, MF->getRegInfo());
      break;
    }
    Node N = operation(Selector, MI, MaxDepth);
    Done = N && Selector.select(N, Result);
  }
  }
  if (Done)
    MI.eraseFromParent();
  return Done;
}

InstructionSelector *
llvm::create@ID@InstructionSelector(const @ID@RegisterBankInfo &RBI) {
  return new @ID@InstructionSelector(RBI);
}
