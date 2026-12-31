#include "StepCosts.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/CodeGen/GlobalISel/GenericMachineInstrs.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include <array>
#include <utility>

using namespace llvm;
using namespace llvm::@ID@;

using Node = RuleSelector::Node;

namespace {

/// Collects the operations that a rule would add.
class StepPlanner {
  RuleSelector &Selector;
  PlannedStep &Step;

public:
  StepPlanner(RuleSelector &Selector, PlannedStep &Step)
      : Selector(Selector), Step(Step) {}

  NewOperation make(Node N) {
    NewOperation New{NewOperation::Constant};
    New.Number = N->Number;
    if (N->Kind == SelectNode::Constant)
      return New;
    New.Kind = NewOperation::Operation;
    New.Op = N->Op;
    New.Memory = N->Memory;
    for (Node Child : N->Children)
      // A branch keeps its target.
      if (Child->Kind != SelectNode::Label)
        New.Operands.push_back(use(Child));
    return New;
  }

  Register use(Node N) {
    N = skipCopies(N);
    Register Reg = N->Reg;
    if (!Reg) {
      Reg = Selector.plannedRegister();
      NewOperation New = make(N);
      Step.New[Reg] = std::move(New);
    }
    ++Step.Uses[Reg];
    return Reg;
  }

  static Node skipCopies(Node N) {
    while (N->Kind == SelectNode::Operation && N->Op == RuleOp::Value && !N->Reg)
      N = N->Children[0];
    return N;
  }
};

/// The only register that MI writes, or none.
Register resultOf(const MachineInstr &MI) {
  if (MI.getNumDefs() != 1)
    return Register();
  Register Reg = MI.getOperand(0).getReg();
  return Reg.isVirtual() ? Reg : Register();
}

bool isAccess(const MachineInstr &MI) {
  return isa<GLoadStore>(MI) || MI.getOpcode() == TargetOpcode::G_BRCOND;
}

/// Whether selection makes a plain copy of MI, which costs nothing.
bool isCopy(const MachineInstr &MI) {
  switch (MI.getOpcode()) {
  case TargetOpcode::COPY:
  case TargetOpcode::G_PTRTOINT:
  case TargetOpcode::G_INTTOPTR:
  case TargetOpcode::G_FREEZE:
  case TargetOpcode::G_CONSTANT_FOLD_BARRIER:
    return true;
  default:
    return isPreISelGenericOptimizationHint(MI.getOpcode());
  }
}

} // namespace

StepCosts::StepCosts(MachineInstr &MI, RuleSelector &Selector,
                     const MachineRegisterInfo &MRI)
    : MI(MI), Selector(Selector), MRI(MRI) {}

/// Goes through the users of MI's result. A tree has MaxDepth operations below the
/// outermost one. So nothing further away has MI in its own.
void StepCosts::findRegion() {
  OperationReader Reader(Selector, MRI);
  if (isAccess(MI))
    Accesses.insert(&MI);
  Register Result = resultOf(MI);
  if (!Result)
    return;
  Above.insert(Result);
  SmallVector<Register, 8> Level = {Result};
  for (unsigned Depth = 0; !Level.empty(); ++Depth) {
    SmallVector<Register, 8> Next;
    // The loop adds values that only pass on another one.
    for (unsigned I = 0; I < Level.size(); ++I) {
      Register Reg = Level[I];
      if (Depth == MaxDepth) {
        Needed.insert(Reg);
        continue;
      }
      for (MachineOperand &Use : MRI.use_nodbg_operands(Reg)) {
        MachineInstr &User = *Use.getParent();
        bool PassesOn = Reader.passesOn(User, Reg);
        if (PassesOn || isExpression(User)) {
          Register Outer = resultOf(User);
          if (Above.insert(Outer))
            (PassesOn ? Level : Next).push_back(Outer);
          continue;
        }
        auto *Access = dyn_cast<GLoadStore>(&User);
        if (isAccess(User) &&
            !(Access && frameAddress(MRI, Access->getPointerReg())))
          Accesses.insert(&User);
        else
          Needed.insert(Reg);
      }
    }
    Level = std::move(Next);
  }
}

PlannedStep StepCosts::plan(const RuleSelector::Combination &C) {
  PlannedStep Step(MI, resultOf(MI));
  StepPlanner Planner(Selector, Step);
  for (auto [Reg, Value] : C.Frozen) {
    NewOperation Copy{NewOperation::Freeze};
    Copy.Operands.push_back(Planner.use(Value));
    Step.New[Reg] = std::move(Copy);
  }
  Node Result = StepPlanner::skipCopies(C.Result);
  if (Step.Result && Result->Reg) {
    Step.Same = Result->Reg;
  } else {
    NewOperation New = Planner.make(Result);
    Step.New[Step.Result] = std::move(New);
  }
  // What nobody needs any more goes away too.
  SmallVector<const MachineInstr *, 8> Open = {&MI};
  Step.Gone.insert(&MI);
  while (!Open.empty()) {
    for (const MachineOperand &Operand : Open.pop_back_val()->uses()) {
      if (!Operand.isReg() || !Operand.getReg().isVirtual())
        continue;
      Register Reg = Operand.getReg();
      const MachineInstr *Def = MRI.getVRegDef(Reg);
      if (!Def || Step.Gone.contains(Def) || resultOf(*Def) != Reg ||
          !Def->wouldBeTriviallyDead() || Step.Uses.lookup(Reg) ||
          Step.Same == Reg)
        continue;
      if (all_of(MRI.use_nodbg_instructions(Reg), [&](const MachineInstr &User) {
            return Step.Gone.contains(&User);
          })) {
        Step.Gone.insert(Def);
        Open.push_back(Def);
      }
    }
  }
  return Step;
}

StepCosts::MaybePrice StepCosts::priceOf(Node N, Register Result) {
  Price P;
  std::optional<Cost> Sum = Selector.price(N, Result, P.Read);
  if (!Sum)
    return std::nullopt;
  P.Cycles = Sum->Cycles;
  P.Bytes = Sum->Bytes;
  return P;
}

/// What it costs to have the value of Reg in this register. Other operations of LLVM's
/// than those of rules cost the same before and after the step, so here they cost nothing.
StepCosts::MaybePrice StepCosts::priceOfValue(Register Reg,
                                              const PlannedStep *Step) {
  Price Nothing;
  auto ByCopy = [&](Register From) {
    Nothing.Read.push_back(From);
    return Nothing;
  };
  OperationReader Reader(Selector, MRI, OperationReader::Selecting, Step);
  Node N = nullptr;
  if (Step) {
    if (Reg == Step->Result && Step->Same)
      return ByCopy(Step->Same);
    auto New = Step->New.find(Reg);
    if (New != Step->New.end()) {
      if (New->second.Kind == NewOperation::Freeze)
        return ByCopy(New->second.Operands[0]);
      N = Reader.operation(New->second);
      return N ? priceOf(N, Reg) : Nothing;
    }
  }
  MachineInstr *Def = MRI.getVRegDef(Reg);
  if (!Def)
    return Nothing;
  if (isCopy(*Def))
    return ByCopy(Def->getOperand(1).getReg());
  if (!frameAddress(MRI, Reg))
    N = Reader.operation(*Def);
  return N ? priceOf(N, Reg) : Nothing;
}

/// The same for a branch, load or store.
StepCosts::MaybePrice StepCosts::priceOfOutermost(MachineInstr &Outer,
                                                  const PlannedStep *Step) {
  const NewOperation *New = nullptr;
  if (Step && &Outer == &MI)
    for (const auto &[Reg, Operation] : Step->New)
      if (Operation.Kind == NewOperation::Operation &&
          (Operation.Op == RuleOp::Branch ||
           infoOf(Operation.Op).AccessesMemory))
        New = &Operation;
  OperationReader Reader(Selector, MRI, OperationReader::Selecting, Step);
  auto *Access = dyn_cast<GLoadStore>(&Outer);
  if (!Access) {
    Register Condition = New ? New->Operands[0] : Outer.getOperand(0).getReg();
    return priceOf(Selector.operation(RuleOp::Branch,
                                      {Reader.condition(Condition),
                                       Selector.target(Outer.getOperand(1))}),
                   Register());
  }
  bool IsStore = isa<GStore>(Outer);
  Register Address = New ? New->Operands[0] : Access->getPointerReg();
  Register Value;
  if (IsStore)
    Value = New ? New->Operands[1] : Access->getReg(0);
  // The instruction for a place in the stack frame is always the same.
  Register Source = Reader.source(Address);
  if (!(Step && Step->New.contains(Source)) && frameAddress(MRI, Source)) {
    Price P;
    if (Value)
      P.Read.push_back(Value);
    return P;
  }
  return priceOf(Reader.access(New ? New->Op : accessOf(*Access).Op, Address,
                               Value, &Access->getMMO()),
                 IsStore ? Register() : Access->getReg(0));
}

/// Whether only the region needs Reg in a register. Otherwise it is there anyway, or
/// counts as if it were.
bool StepCosts::isInside(Register Reg, unsigned Levels) {
  if (auto Known = Inside.find(Reg); Known != Inside.end())
    return Known->second;
  OperationReader Reader(Selector, MRI);
  bool Is =
      all_of(MRI.use_nodbg_instructions(Reg), [&](MachineInstr &User) {
        if (&User == &MI || Accesses.contains(&User))
          return true;
        Register Outer = resultOf(User);
        if (!Outer)
          return false;
        if (Above.contains(Outer) || Kept.contains(Outer))
          return true;
        return (isExpression(User) || isCopy(User)) && Levels > 0 &&
               isInside(Outer, Levels - 1);
      });
  Inside[Reg] = Is;
  return Is;
}

/// The costs before or after a step.
struct StepCosts::Side {
  const PlannedStep *Step;
  uint64_t Cycles = 0;
  uint64_t Bytes = 0;
  /// What the instructions read, and which of it has its price in the sum already.
  SmallSetVector<Register, 16> Read;
  SmallSetVector<Register, 16> Priced;

  /// Returns false if there is no price.
  bool add(const MaybePrice &P) {
    if (!P)
      return false;
    Cycles += P->Cycles;
    Bytes += P->Bytes;
    for (Register Reg : P->Read)
      if (Reg.isVirtual())
        Read.insert(Reg);
    return true;
  }
};

std::optional<RuleSelector::Change>
StepCosts::changeOf(const RuleSelector::Combination &C) {
  if (Accesses.empty() && Above.empty())
    findRegion();
  PlannedStep Step = plan(C);

  // A value that the pattern covers can stay, because something else needs it too. What it
  // reads can then be shared with the new operations, so it belongs to the comparison.
  Kept.clear();
  Inside.clear();
  SmallVector<Register, 4> Others;
  copy_if(C.Covered, std::back_inserter(Others),
          [&](Register Reg) { return !isInside(Reg); });
  Kept.insert(Others.begin(), Others.end());
  Inside.clear();

  std::array<Side, 2> Sides = {Side{nullptr}, Side{&Step}};
  auto &[Before, After] = Sides;
  auto AddValue = [&](Side &S, Register Reg) {
    if (!S.Priced.insert(Reg))
      return true;
    if (S.Step)
      return S.add(priceOfValue(Reg, S.Step));
    auto [Place, IsNew] = ValuesBefore.try_emplace(Reg);
    if (IsNew)
      Place->second = priceOfValue(Reg, nullptr);
    return S.add(Place->second);
  };
  for (MachineInstr *Access : Accesses) {
    auto [Place, IsNew] = AccessesBefore.try_emplace(Access);
    if (IsNew)
      Place->second = priceOfOutermost(*Access, nullptr);
    if (!Before.add(Place->second) ||
        !After.add(priceOfOutermost(*Access, &Step)))
      return std::nullopt;
  }
  for (Side &S : Sides)
    for (Register Reg : concat<const Register>(Needed, Kept))
      if (!AddValue(S, Reg))
        return std::nullopt;

  // The values that these read, and so on. One that both sides read costs the same if MI is
  // not in it, so both can leave it out. If only one side has read it until now, that one
  // counts it, and then the other must too when it comes to it.
  for (bool Changes = true; Changes;) {
    Changes = false;
    for (unsigned Own : {0, 1}) {
      Side &S = Sides[Own], &Other = Sides[1 - Own];
      // AddValue adds to this list.
      for (unsigned I = 0; I < S.Read.size(); ++I) {
        Register Reg = S.Read[I];
        if (S.Priced.contains(Reg))
          continue;
        if (!Step.New.contains(Reg)) {
          bool IsSame = !Above.contains(Reg) && Other.Read.contains(Reg) &&
                        !Other.Priced.contains(Reg);
          if (IsSame || !isInside(Reg))
            continue;
        }
        Changes = true;
        if (!AddValue(S, Reg))
          return std::nullopt;
      }
    }
  }
  return RuleSelector::Change(int64_t(After.Cycles - Before.Cycles),
                              int64_t(After.Bytes - Before.Bytes));
}
