#include "Operations.h"
#include "ABI.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/CodeGen/GlobalISel/GenericMachineInstrs.h"
#include "llvm/CodeGen/GlobalISel/MIPatternMatch.h"
#include "llvm/CodeGen/GlobalISel/Utils.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/InstrTypes.h"
#include "llvm/Support/ErrorHandling.h"

using namespace llvm;
using namespace llvm::@ID@;
using namespace llvm::MIPatternMatch;

using Node = RuleSelector::Node;

static RuleOp comparisonOf(CmpInst::Predicate Predicate) {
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

CmpInst::Predicate llvm::@ID@::predicateOf(RuleOp Comparison) {
  return *find_if(CmpInst::ICmpPredicates(), [&](CmpInst::Predicate P) {
    return comparisonOf(P) == Comparison;
  });
}

Access llvm::@ID@::accessOf(const GLoadStore &MI) {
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

bool llvm::@ID@::isUnderaligned(uint64_t Bits, uint64_t AlignInBits) {
  return StrictAlignment && Bits <= 32 && AlignInBits < Bits;
}

const NewOperation *OperationReader::planned(Register Reg) const {
  if (!Step)
    return nullptr;
  auto Place = Step->New.find(Reg);
  return Place == Step->New.end() ? nullptr : &Place->second;
}

Register OperationReader::source(Register Reg) const {
  if (planned(Reg))
    return Reg;
  Reg = getSrcRegIgnoringCopies(Reg, MRI);
  return Step && Step->Same && Reg == Step->Result ? source(Step->Same) : Reg;
}

/// Whether MI is `and x 1` of a comparison, which is 0 or 1 already.
bool OperationReader::isBooleanMask(const MachineInstr &MI) const {
  if (getIConstantVRegSExtVal(MI.getOperand(2).getReg(), MRI) != 1)
    return false;
  Register Value = source(MI.getOperand(1).getReg());
  if (const NewOperation *New = planned(Value))
    return New->Kind == NewOperation::Operation && isComparison(New->Op);
  return getOpcodeDef<GICmp>(Value, MRI);
}

/// Whether MI only makes a number of a pointer, or the other way round.
static bool isCast(const MachineInstr &MI) {
  return MI.getOpcode() == TargetOpcode::G_PTRTOINT ||
         MI.getOpcode() == TargetOpcode::G_INTTOPTR;
}

bool OperationReader::passesOn(const MachineInstr &MI, Register Reg) const {
  switch (MI.getOpcode()) {
  // Another instruction reads a physical register.
  case TargetOpcode::COPY:
    return MI.getOperand(0).getReg().isVirtual();
  case TargetOpcode::G_AND:
    return isBooleanMask(MI) && MI.getOperand(1).getReg() == Reg;
  default:
    return isCast(MI) || isPreISelGenericOptimizationHint(MI.getOpcode());
  }
}

bool OperationReader::isShared(Register Reg) const {
  if (!Reg)
    return false;
  unsigned Uses = 0;
  SmallVector<Register, 4> Open = {Reg};
  while (!Open.empty()) {
    Register Next = Open.pop_back_val();
    if (Step) {
      Uses += Step->Uses.lookup(Next);
      if (Next == Step->Same)
        Open.push_back(Step->Result);
      // Only the result of the old operation has real users.
      if (planned(Next) && Next != Step->Result)
        continue;
    }
    for (const MachineOperand &Use : MRI.use_nodbg_operands(Next)) {
      const MachineInstr &MI = *Use.getParent();
      if (Step && Step->Gone.contains(&MI))
        continue;
      if (passesOn(MI, Next))
        Open.push_back(MI.getOperand(0).getReg());
      else if (++Uses > 1)
        return true;
    }
  }
  return Uses > 1;
}

bool llvm::@ID@::isExpression(const MachineInstr &MI) {
  switch (MI.getOpcode()) {
  case TargetOpcode::G_ICMP:
  case TargetOpcode::G_SELECT:
  case TargetOpcode::G_SEXT_INREG:
    return true;
  default:
    return operationOf(MI.getOpcode()).has_value();
  }
}

Node OperationReader::tree(Register Reg, unsigned Depth) {
  if (Step) {
    Reg = source(Reg);
    if (const NewOperation *New = planned(Reg)) {
      bool IsRead = Depth > 0 || New->Kind == NewOperation::Constant;
      Node N = IsRead ? operation(*New, Depth - 1, Reg) : nullptr;
      return N ? N : Selector.value(Reg);
    }
  }
  // A rule cannot take a stack address apart, because then the offset would no
  // longer be a part of the instruction that uses the address.
  bool IsWhole = Purpose == Combining && frameAddress(MRI, Reg);
  MachineInstr *MI = IsWhole ? nullptr : getDefIgnoringCopies(Reg, MRI);
  // What does not count ignores the depth, or adds 1 to it again.
  if (MI && (Depth > 0 || isCast(*MI) || MI->getOpcode() == TargetOpcode::G_CONSTANT))
    if (Node N = operation(*MI, Depth - 1, MI->getOperand(0).getReg()))
      return N;
  return Selector.value(getSrcRegIgnoringCopies(Reg, MRI));
}

Node OperationReader::operation(MachineInstr &MI, unsigned Depth,
                                Register Reg) {
  auto Operand = [&](unsigned Index) {
    return tree(MI.getOperand(Index).getReg(), Depth);
  };
  bool IsShared = isShared(Reg);
  switch (MI.getOpcode()) {
  case TargetOpcode::G_CONSTANT:
    return Selector.constant(MI.getOperand(1).getCImm()->getSExtValue(), Reg,
                             IsShared);
  // LLVM lets each use of an undefined value read something else, but a proof
  // gives the operand of a rule one value. No later pass makes new undefined
  // values where code runs: docs/instruction-selection.md says why.
  // TODO: Check whether this is still needed with an LLVM that has FREEZE.
  // A `combine` rule leaves the value undefined, and freezes it where needed.
  case TargetOpcode::G_IMPLICIT_DEF:
    return Purpose == Combining ? nullptr : Selector.constant(0, Reg, IsShared);
  case TargetOpcode::G_PTRTOINT:
  case TargetOpcode::G_INTTOPTR:
    return tree(MI.getOperand(1).getReg(), Depth + 1);
  case TargetOpcode::G_ICMP: {
    auto Predicate = CmpInst::Predicate(MI.getOperand(1).getPredicate());
    return Selector.operation(comparisonOf(Predicate), {Operand(2), Operand(3)},
                              {}, Reg, IsShared);
  }
  case TargetOpcode::G_SELECT:
    return Selector.operation(
        RuleOp::Select,
        {condition(MI.getOperand(1).getReg()), Operand(2), Operand(3)},
        {}, Reg, IsShared);
  case TargetOpcode::G_SEXT_INREG: {
    int64_t Bits = MI.getOperand(2).getImm();
    if (Bits == 8 || Bits == 16)
      return Selector.operation(Bits == 8 ? RuleOp::Sext8 : RuleOp::Sext16,
                                Operand(1), {}, Reg, IsShared);
    Node Shift = Selector.constant(32 - Bits);
    return Selector.operation(
        RuleOp::Shrs,
        {Selector.operation(RuleOp::Shl, {Operand(1), Shift}), Shift}, {}, Reg,
        IsShared);
  }
  case TargetOpcode::G_AND:
    // The comparison itself, as if the mask were not there.
    if (isBooleanMask(MI))
      return tree(MI.getOperand(1).getReg(), Depth + 1);
  }
  std::optional<RuleOp> Op = operationOf(MI.getOpcode());
  if (!Op)
    return nullptr;
  SmallVector<Node, 3> Operands;
  for (unsigned Index = 1; Index < MI.getNumOperands(); ++Index)
    Operands.push_back(Operand(Index));
  return Selector.operation(*Op, Operands, {}, Reg, IsShared);
}

Node OperationReader::operation(const NewOperation &New, unsigned Depth,
                                Register Reg) {
  if (New.Kind == NewOperation::Constant)
    return Selector.constant(New.Number, Reg, isShared(Reg));
  if (New.Kind == NewOperation::Freeze || infoOf(New.Op).AccessesMemory)
    return nullptr;
  SmallVector<Node, 3> Operands;
  for (Register Operand : New.Operands)
    Operands.push_back(New.Op == RuleOp::Select && Operands.empty()
                           ? condition(Operand)
                           : tree(Operand, Depth));
  return Selector.operation(New.Op, Operands, {}, Reg, isShared(Reg));
}

Node OperationReader::condition(Register Reg) {
  Node N = tree(Reg);
  if (N->Kind == SelectNode::Operation && isComparison(N->Op))
    return N;
  return Selector.operation(RuleOp::Ne, {N, Selector.constant(0)});
}

Node OperationReader::access(GLoadStore &MI) {
  return access(accessOf(MI).Op, MI.getPointerReg(),
                isa<GStore>(MI) ? MI.getReg(0) : Register(), &MI.getMMO());
}

Node OperationReader::access(RuleOp Op, Register Address, Register Value,
                             ArrayRef<MachineMemOperand *> Memory) {
  SmallVector<Node, 2> Operands = {tree(Address)};
  if (Value)
    Operands.push_back(tree(Value));
  return Selector.operation(Op, Operands, Memory);
}

std::optional<std::pair<int, int64_t>>
llvm::@ID@::frameAddress(const MachineRegisterInfo &MRI, Register Reg) {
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
