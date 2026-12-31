#include "Combines.h"
#include "Operations.h"
#include "Rules.h"
#include "StepCosts.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/CodeGen/GlobalISel/CSEInfo.h"
#include "llvm/CodeGen/GlobalISel/CombinerHelper.h"
#include "llvm/CodeGen/GlobalISel/GenericMachineInstrs.h"
#include "llvm/CodeGen/GlobalISel/MachineIRBuilder.h"
#include "llvm/CodeGen/GlobalISel/Utils.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/CodeGen/TargetRegisterInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/CodeGenTypes/LowLevelType.h"
#include "llvm/Support/raw_ostream.h"

using namespace llvm;
using namespace llvm::@ID@;

using Node = RuleSelector::Node;

namespace {

const LLT s32 = LLT::scalar(32);
const LLT p0 = LLT::pointer(0, 32);

/// Builds LLVM's operations for the nodes of a replacement, before MI. None gets
/// a flag such as `nuw`: a proof says nothing about these.
class OperationBuilder {
  MachineInstr &MI;
  MachineIRBuilder &B;
  GISelCSEInfo &CSE;
  MachineRegisterInfo &MRI;
  /// The real registers of planned ones.
  DenseMap<Register, Register> Built;

public:
  OperationBuilder(MachineInstr &MI, MachineIRBuilder &B, GISelCSEInfo &CSE)
      : MI(MI), B(B), CSE(CSE), MRI(*B.getMRI()) {
    B.setInstrAndDebugLoc(MI);
  }

  /// A register with the value of N, as a number or a pointer.
  Register build(Node N, LLT Type) {
    // One that is there already stays the same: the costs count it as such.
    if (N->Kind == SelectNode::Constant && !N->Reg)
      return B.buildConstant(Type, N->Number).getReg(0);
    Register Reg = N->Reg ? N->Reg : calculate(N);
    if (auto Place = Built.find(Reg); Place != Built.end())
      Reg = Place->second;
    return MRI.getType(Reg) == Type ? Reg : B.buildCast(Type, Reg).getReg(0);
  }

  /// The same for the planned register Planned, with one number for all uses, also if
  /// LLVM calls it undefined.
  void freeze(Register Planned, Node N) {
    Register Reg = build(N, N->Reg ? MRI.getType(N->Reg) : s32);
    Built[Planned] = B.buildFreeze(MRI.getType(Reg), Reg).getReg(0);
  }

  /// The store of N. It is the one of MI, which must go away.
  void store(Node N) {
    Register Value = build(N->Children[1], s32);
    B.buildStore(Value, build(N->Children[0], p0), *N->Memory[0]);
  }

private:
  /// The load of N, which is the one of MI too.
  Register load(Node N, unsigned Opcode) {
    Register Address = build(N->Children[0], p0);
    return B.buildLoadInstr(Opcode, s32, Address, *N->Memory[0]).getReg(0);
  }

  Register calculate(Node N) {
    // The operand of a load is an address, and no number.
    switch (N->Op) {
    case RuleOp::Load8u:
    case RuleOp::Load16u:
      return load(N, TargetOpcode::G_ZEXTLOAD);
    case RuleOp::Load8s:
    case RuleOp::Load16s:
      return load(N, TargetOpcode::G_SEXTLOAD);
    case RuleOp::Load32:
      return load(N, TargetOpcode::G_LOAD);
    default:
      break;
    }
    SmallVector<SrcOp, 3> Operands;
    for (Node Child : N->Children)
      Operands.push_back(build(Child, s32));
    // B uses an operation again that is there already. If it found MI, which the
    // result replaces, the result would be calculated from itself.
    CSE.handleRemoveInst(&MI);
    if (isComparison(N->Op))
      return B.buildICmp(predicateOf(N->Op), s32, Operands[0], Operands[1])
          .getReg(0);
    switch (N->Op) {
    case RuleOp::Value:
      return Operands[0].getReg();
    case RuleOp::Sext8:
      return B.buildSExtInReg(s32, Operands[0], 8).getReg(0);
    case RuleOp::Sext16:
      return B.buildSExtInReg(s32, Operands[0], 16).getReg(0);
    case RuleOp::Select:
      return B.buildSelect(s32, Operands[0], Operands[1], Operands[2])
          .getReg(0);
    default:
      return B.buildInstr(opcodeOf(N->Op), {s32}, Operands).getReg(0);
    }
  }
};

} // namespace

/// The operation of MI, or nothing if no rule may change it.
static Node read(MachineInstr &MI, RuleSelector &Selector,
                 const MachineRegisterInfo &MRI) {
  OperationReader Reader(Selector, MRI, OperationReader::Combining);
  if (MI.getOpcode() == TargetOpcode::G_BRCOND)
    return Selector.operation(RuleOp::Branch,
                              {Reader.condition(MI.getOperand(0).getReg()),
                               Selector.target(MI.getOperand(1))});
  if (auto *Access = dyn_cast<GLoadStore>(&MI)) {
    // The legalizer splits these, so none should be here. Rules are only right
    // for addresses that the ISA allows.
    if (isUnderaligned(Access->getMemSizeInBits().getValue(),
                       Access->getAlign().value() * 8))
      return nullptr;
    return Reader.access(*Access);
  }
  if (!isPreISelGenericOpcode(MI.getOpcode()) || MI.getNumExplicitDefs() != 1)
    return nullptr;
  Register Result = MI.getOperand(0).getReg();
  if (frameAddress(MRI, Result))
    return nullptr;
  // A cast only hands on the result of another operation, which has its own turn.
  Node N = Reader.operation(MI, MaxDepth, Result);
  return N && N->Kind == SelectNode::Operation && N->Reg == Result ? N : nullptr;
}

/// Writes N as in a rule file, with registers and blocks in place of the names.
static void print(Node N, const MachineRegisterInfo &MRI, raw_ostream &OS) {
  switch (N->Kind) {
  case SelectNode::Constant:
    OS << int32_t(N->Number);
    return;
  case SelectNode::Value:
    // The reader does not read a constant below the last operation.
    if (std::optional<int64_t> Number = getIConstantVRegSExtVal(N->Reg, MRI))
      OS << *Number;
    else
      OS << printReg(N->Reg);
    return;
  case SelectNode::Label:
    OS << printMBBReference(*N->Target->getMBB());
    return;
  case SelectNode::Symbol:
    llvm_unreachable("no combine rule reads a symbol");
  case SelectNode::Operation:
    OS << '(' << infoOf(N->Op).Name;
    for (Node Child : N->Children) {
      OS << ' ';
      print(Child, MRI, OS);
    }
    OS << ')';
  }
}

std::string llvm::@ID@::describeExpression(MachineInstr &MI,
                                           const MachineRegisterInfo &MRI) {
  std::string Text;
  raw_string_ostream OS(Text);
  RuleSelector Selector(*MI.getParent(), MI, MI.getDebugLoc());
  if (Node N = read(MI, Selector, MRI)) {
    print(N, MRI, OS);
    return Text;
  }
  // One of LLVM's rules can change this, but none of ours.
  const MachineFunction &MF = *MI.getMF();
  OperationReader Reader(Selector, MRI, OperationReader::Combining);
  OS << '(' << MF.getSubtarget().getInstrInfo()->getName(MI.getOpcode());
  for (const MachineOperand &Operand : MI.uses()) {
    OS << ' ';
    if (Operand.isImm())
      OS << Operand.getImm();
    else if (!Operand.isReg())
      OS << '_';
    else if (Operand.getReg().isVirtual())
      print(Reader.tree(Operand.getReg()), MRI, OS);
    else
      OS << '_';
  }
  OS << ')';
  return Text;
}

const char *llvm::@ID@::applyCombineRule(MachineInstr &MI, MachineIRBuilder &B,
                                         const CombinerHelper &Helper,
                                         GISelCSEInfo &CSE, StepCosts &Costs) {
  MachineRegisterInfo &MRI = *B.getMRI();
  // It inserts nothing here.
  RuleSelector Selector(*MI.getParent(), MI, MI.getDebugLoc());
  Node N = read(MI, Selector, MRI);
  if (!N)
    return nullptr;
  auto Combined = Selector.combine(N, [&](const RuleSelector::Combination &C) {
    return Costs.changeOf(MI, Selector, C);
  });
  if (!Combined)
    return nullptr;
  Costs.willApply(MI, Selector, *Combined);
  OperationBuilder Builder(MI, B, CSE);
  for (auto [Planned, Value] : Combined->Frozen)
    Builder.freeze(Planned, Value);
  Node Result = Combined->Result;
  if (MI.getOpcode() == TargetOpcode::G_BRCOND) {
    // The rule keeps the target.
    Helper.replaceRegOpWith(MRI, MI.getOperand(0),
                            Builder.build(Result->Children[0], s32));
  } else if (isa<GStore>(MI)) {
    Builder.store(Result);
    MI.eraseFromParent();
  } else {
    Register Old = MI.getOperand(0).getReg();
    // The target of a call already has a register class. The new register takes it over, or
    // is copied to the old one. `replaceSingleDefInstWithReg` allows neither.
    Helper.replaceRegWith(MRI, Old, Builder.build(Result, MRI.getType(Old)));
    MI.eraseFromParent();
  }
  return Combined->From->Name;
}
