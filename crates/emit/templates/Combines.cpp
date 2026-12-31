#include "Combines.h"
#include "Operations.h"
#include "Rules.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/CodeGen/GlobalISel/CSEInfo.h"
#include "llvm/CodeGen/GlobalISel/CombinerHelper.h"
#include "llvm/CodeGen/GlobalISel/MachineIRBuilder.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGenTypes/LowLevelType.h"

using namespace llvm;
using namespace llvm::@ID@;

using Node = RuleSelector::Node;

namespace {

const LLT s32 = LLT::scalar(32);

/// Builds LLVM's operations for the nodes of a replacement, before MI. None gets
/// a flag such as `nuw`: a proof says nothing about these.
class OperationBuilder {
  MachineInstr &MI;
  MachineIRBuilder &B;
  GISelCSEInfo &CSE;
  MachineRegisterInfo &MRI;

public:
  OperationBuilder(MachineInstr &MI, MachineIRBuilder &B, GISelCSEInfo &CSE)
      : MI(MI), B(B), CSE(CSE), MRI(*B.getMRI()) {
    B.setInstrAndDebugLoc(MI);
  }

  /// A register with the value of N, as a number or a pointer.
  Register build(Node N, LLT Type) {
    if (N->Kind == SelectNode::Constant)
      return B.buildConstant(Type, N->Number).getReg(0);
    Register Reg = N->Reg ? N->Reg : calculate(N);
    return MRI.getType(Reg) == Type ? Reg : B.buildCast(Type, Reg).getReg(0);
  }

  /// The same, with one number for all uses, also if LLVM calls it undefined.
  Register freeze(Node N) {
    Register Reg = build(N, N->Reg ? MRI.getType(N->Reg) : s32);
    return B.buildFreeze(MRI.getType(Reg), Reg).getReg(0);
  }

private:
  Register calculate(Node N) {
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

const char *llvm::@ID@::applyCombineRule(MachineInstr &MI, MachineIRBuilder &B,
                                         const CombinerHelper &Helper,
                                         GISelCSEInfo &CSE) {
  MachineRegisterInfo &MRI = *B.getMRI();
  if (!isPreISelGenericOpcode(MI.getOpcode()) || MI.getNumExplicitDefs() != 1)
    return nullptr;
  Register Result = MI.getOperand(0).getReg();
  if (frameAddress(MRI, Result))
    return nullptr;
  // It inserts nothing here.
  RuleSelector Selector(*MI.getParent(), MI, MI.getDebugLoc());
  Node N = OperationReader(Selector, MRI, OperationReader::Combining)
               .operation(MI, MaxDepth, Result);
  // A cast only hands on the result of another operation, which has its own turn.
  if (!N || N->Kind != SelectNode::Operation || N->Reg != Result)
    return nullptr;
  OperationBuilder Builder(MI, B, CSE);
  auto Combined =
      Selector.combine(N, [&](Node Value) { return Builder.freeze(Value); });
  if (!Combined)
    return nullptr;
  Helper.replaceSingleDefInstWithReg(
      MI, Builder.build(Combined->Result, MRI.getType(Result)));
  return Combined->Rule;
}
