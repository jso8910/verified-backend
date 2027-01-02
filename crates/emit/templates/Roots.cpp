#include "Roots.h"
#include "Operations.h"
#include "Rules.h"
#include "llvm/ADT/PostOrderIterator.h"
#include "llvm/ADT/STLFunctionalExtras.h"
#include "llvm/ADT/SmallSet.h"
#include "llvm/CodeGen/GlobalISel/GenericMachineInstrs.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/Support/raw_ostream.h"

using namespace llvm;
using namespace llvm::@ID@;

using Node = RuleSelector::Node;

/// What MI calculates, as the instruction selector reads it. Null if that is no operation of
/// the rules.
static Node read(MachineInstr &MI, RuleSelector &Selector,
                 OperationReader &Reader) {
  if (MI.getOpcode() == TargetOpcode::G_BRCOND)
    return Selector.operation(RuleOp::Branch,
                              {Reader.condition(MI.getOperand(0).getReg()),
                               Selector.target(MI.getOperand(1))});
  if (auto *Access = dyn_cast<GLoadStore>(&MI))
    return Reader.access(*Access);
  Node N = Reader.operation(MI);
  return N && N->Kind == SelectNode::Operation ? N : nullptr;
}

/// Writes N, which has no register of its own, as a pattern. Found gets each register of an
/// operation in it, and returns the number of that operation.
static void writeTree(Node N, raw_ostream &OS,
                      function_ref<unsigned(Register)> Found) {
  switch (N->Kind) {
  case SelectNode::Operation:
    if (N->Reg) {
      OS << '$' << Found(N->Reg);
      return;
    }
    OS << '(' << infoOf(N->Op).Name;
    for (Node Child : N->Children) {
      OS << ' ';
      writeTree(Child, OS, Found);
    }
    OS << ')';
    return;
  case SelectNode::Constant:
    OS << N->Number;
    return;
  case SelectNode::Label:
    OS << "@_";
    return;
  case SelectNode::Value:
  case SelectNode::Symbol:
    OS << "$_";
  }
}

void Roots::start(MachineFunction &MF) {
  Numbers.clear();
  ByNumber.clear();
  Calculated.clear();
  if (!marksRules())
    return;
  // The others are never selected, and can have operations that are not legal.
  ReversePostOrderTraversal<MachineFunction *> Reachable(&MF);
  for (MachineBasicBlock *MBB : Reachable)
    for (MachineInstr &MI : *MBB)
      if (isPreISelGenericOpcode(MI.getOpcode()))
        Numbers.try_emplace(&MI, Numbers.size());

  const MachineRegisterInfo &MRI = MF.getRegInfo();
  for (MachineBasicBlock *MBB : Reachable)
    for (MachineInstr &MI : *MBB) {
      auto Place = Numbers.find(&MI);
      if (Place == Numbers.end())
        continue;
      RuleSelector Selector(*MBB, MI, MI.getDebugLoc());
      OperationReader Reader(Selector, MRI);
      Node N = read(MI, Selector, Reader);
      if (!N)
        continue;
      auto NumberOf = [&](Register Reg) {
        return Numbers.find(MRI.getVRegDef(Reg))->second;
      };
      unsigned Number = Place->second;
      Register Result = MI.getNumExplicitDefs() ? MI.getOperand(0).getReg()
                                                : Register();
      Root &R = ByNumber[Number];
      // The reader went through MI to the operation with this register.
      R.IsOperation = !N->Reg;
      if (!R.IsOperation) {
        R.Parts = {NumberOf(N->Reg)};
        Calculated[Result] = R.Parts[0];
        continue;
      }
      if (Result)
        Calculated[Result] = Number;
      std::string Tree;
      raw_string_ostream OS(Tree);
      writeTree(N, OS, [&](Register Reg) {
        return R.Parts.emplace_back(NumberOf(Reg));
      });
      recordOperation(MF, Number, Reader.isShared(Result), Tree);
    }
}

Origin Roots::originOf(const MachineInstr &MI) const {
  auto Place = Numbers.find(&MI);
  return Place == Numbers.end() || !ByNumber.contains(Place->second)
             ? Origin()
             : Origin::ofRoot(Place->second);
}

void Roots::finish(
    MachineInstr &MI, iterator_range<MachineBasicBlock::iterator> Inserted) const {
  auto Place = Numbers.find(&MI);
  if (Place == Numbers.end() || !ByNumber.contains(Place->second))
    return;
  SmallSet<unsigned, 8> Read;
  for (const MachineInstr &New : Inserted)
    for (const MachineOperand &Operand : New.all_uses())
      if (auto Operation = Calculated.find(Operand.getReg());
          Operation != Calculated.end())
        Read.insert(Operation->second);

  SmallVector<unsigned, 8> Covered;
  SmallSet<unsigned, 8> Seen = {Place->second};
  SmallVector<unsigned, 8> Open = {Place->second};
  while (!Open.empty()) {
    unsigned Number = Open.pop_back_val();
    const Root &R = ByNumber.find(Number)->second;
    if (R.IsOperation)
      Covered.push_back(Number);
    for (unsigned Part : R.Parts)
      if (!Read.contains(Part) && Seen.insert(Part).second)
        Open.push_back(Part);
  }
  llvm::sort(Covered);
  recordCovered(*MI.getMF(), Place->second, Covered);
}
