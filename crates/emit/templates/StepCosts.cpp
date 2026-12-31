#include "StepCosts.h"
#include "MCTargetDesc/InternalError.h"
#include "llvm/ADT/APInt.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/CodeGen/GlobalISel/CSEInfo.h"
#include "llvm/CodeGen/GlobalISel/GenericMachineInstrs.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/InstrTypes.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/raw_ostream.h"
#include <utility>

using namespace llvm;
using namespace llvm::@ID@;

using Node = RuleSelector::Node;

namespace {

cl::opt<bool> ChecksSteps("@NAME@-test-check-combines", cl::Hidden,
                          cl::desc("Compare each step with the whole function"));

/// What LLVM's builder calculates itself, instead of making this operation.
std::optional<int64_t> fold(RuleOp Op, ArrayRef<int64_t> Numbers) {
  if (Op == RuleOp::Select || Op == RuleOp::Value || infoOf(Op).AccessesMemory ||
      Op == RuleOp::Branch)
    return std::nullopt;
  const APInt A(32, Numbers[0], /*isSigned=*/true, /*implicitTrunc=*/true);
  if (Op == RuleOp::Sext8 || Op == RuleOp::Sext16)
    return A.trunc(Op == RuleOp::Sext8 ? 8 : 16).getSExtValue();
  if (Numbers.size() != 2)
    return std::nullopt;
  const APInt B(32, Numbers[1], /*isSigned=*/true, /*implicitTrunc=*/true);
  if (isComparison(Op))
    return ICmpInst::compare(A, B, predicateOf(Op));
  switch (opcodeOf(Op)) {
  case TargetOpcode::G_ADD:
    return (A + B).getSExtValue();
  case TargetOpcode::G_SUB:
    return (A - B).getSExtValue();
  case TargetOpcode::G_MUL:
    return (A * B).getSExtValue();
  case TargetOpcode::G_AND:
    return (A & B).getSExtValue();
  case TargetOpcode::G_OR:
    return (A | B).getSExtValue();
  case TargetOpcode::G_XOR:
    return (A ^ B).getSExtValue();
  case TargetOpcode::G_SHL:
    return A.shl(B).getSExtValue();
  case TargetOpcode::G_LSHR:
    return A.lshr(B).getSExtValue();
  case TargetOpcode::G_ASHR:
    return A.ashr(B).getSExtValue();
  case TargetOpcode::G_SMIN:
    return APIntOps::smin(A, B).getSExtValue();
  case TargetOpcode::G_SMAX:
    return APIntOps::smax(A, B).getSExtValue();
  case TargetOpcode::G_UMIN:
    return APIntOps::umin(A, B).getSExtValue();
  case TargetOpcode::G_UMAX:
    return APIntOps::umax(A, B).getSExtValue();
  default:
    break;
  }
  if (B.isZero())
    return std::nullopt;
  switch (opcodeOf(Op)) {
  case TargetOpcode::G_UDIV:
    return A.udiv(B).getSExtValue();
  case TargetOpcode::G_SDIV:
    return A.sdiv(B).getSExtValue();
  case TargetOpcode::G_UREM:
    return A.urem(B).getSExtValue();
  case TargetOpcode::G_SREM:
    return A.srem(B).getSExtValue();
  default:
    return std::nullopt;
  }
}

bool isAccess(const NewOperation &New) {
  return New.Kind == NewOperation::Operation &&
         (New.Op == RuleOp::Branch || infoOf(New.Op).AccessesMemory);
}

/// The key of an operation with these operands in this block.
OperationKey complete(OperationKey Operands, const MachineBasicBlock &MBB,
                      unsigned Opcode, LLT Type) {
  Operands.append({MBB.getNumber(), Opcode, int64_t(Type.getUniqueRAWLLTData())});
  return Operands;
}

const LLT s32 = LLT::scalar(32);
const LLT p0 = LLT::pointer(0, 32);

/// Plans the operations that `Combines.cpp` would build for a rule. LLVM's builder
/// calculates with constants, and uses an equal operation of the block again. So this must
/// do the same. A mistake here can only make a step seem cheaper or dearer than it is.
class StepPlanner {
  RuleSelector &Selector;
  const MachineRegisterInfo &MRI;
  const GISelCSEInfo &CSE;
  const EqualOperations &Known;
  PlannedStep &Step;
  std::map<OperationKey, Register> Planned;

public:
  /// The equal operations that the step uses again.
  SmallVector<const EqualOperations::value_type *, 2> Again;

  StepPlanner(RuleSelector &Selector, const MachineRegisterInfo &MRI,
              const GISelCSEInfo &CSE, const EqualOperations &Known,
              PlannedStep &Step)
      : Selector(Selector), MRI(MRI), CSE(CSE), Known(Known), Step(Step) {}

  /// The operation of these equal ones that the step uses again, if there is one. It is
  /// not the one that the step replaces.
  MachineInstr *choose(const EqualOperations::value_type &Same) const {
    for (MachineInstr *MI : Same.second)
      if (MI != &Step.Old)
        return MI;
    return nullptr;
  }

  void plan(const RuleSelector::Combination &C) {
    for (auto [Reg, Value] : C.Frozen) {
      NewOperation Copy{NewOperation::Freeze};
      Copy.Operands.push_back(registerOf(Value, s32));
      Step.New[Reg] = std::move(Copy);
    }
    Node Result = skipCopies(C.Result);
    if (!Step.Result) {
      Step.New[Step.Result] = make(Result);
    } else {
      Register Reg = registerOf(Result, MRI.getType(Step.Result));
      auto New = Step.New.find(Reg);
      if (New == Step.New.end()) {
        Step.Same = Reg;
      } else {
        // The new operation takes the place of the old one.
        NewOperation Last = std::move(New->second);
        Step.New.erase(New);
        Step.New[Step.Result] = std::move(Last);
      }
    }
    countUses();
  }

private:
  static Node skipCopies(Node N) {
    while (N->Kind == SelectNode::Operation && N->Op == RuleOp::Value && !N->Reg)
      N = N->Children[0];
    return N;
  }

  /// The register of N. A new constant gets this type at once.
  Register registerOf(Node N, LLT Type) {
    N = skipCopies(N);
    if (N->Reg)
      return N->Reg;
    NewOperation New = make(N);
    std::optional<OperationKey> Key =
        keyOf(New, N->Kind == SelectNode::Constant ? Type : s32);
    if (Key) {
      if (auto Same = Known.find(*Key); Same != Known.end())
        if (MachineInstr *Old = choose(*Same)) {
          Again.push_back(&*Same);
          return Old->getOperand(0).getReg();
        }
      if (auto Place = Planned.find(*Key); Place != Planned.end())
        return Place->second;
    }
    Register Reg = Selector.plannedRegister();
    Step.New[Reg] = std::move(New);
    if (Key)
      Planned[*Key] = Reg;
    return Reg;
  }

  /// Nothing if LLVM's builder never looks for an equal one.
  std::optional<OperationKey> keyOf(const NewOperation &New, LLT Type) const {
    OperationKey Key;
    unsigned Opcode = TargetOpcode::G_CONSTANT;
    if (New.Kind == NewOperation::Constant) {
      Key.push_back(int32_t(New.Number));
    } else {
      if (isAccess(New) || isComparison(New.Op))
        return std::nullopt;
      for (Register Operand : New.Operands)
        Key.push_back(Operand.id());
      switch (New.Op) {
      case RuleOp::Sext8:
      case RuleOp::Sext16:
        Opcode = TargetOpcode::G_SEXT_INREG;
        Key.push_back(New.Op == RuleOp::Sext8 ? 8 : 16);
        break;
      case RuleOp::Select:
        Opcode = TargetOpcode::G_SELECT;
        break;
      default:
        Opcode = opcodeOf(New.Op);
      }
    }
    if (!CSE.shouldCSE(Opcode))
      return std::nullopt;
    return complete(std::move(Key), *Step.Old.getParent(), Opcode, Type);
  }

  /// Leaves out what the result does not need.
  void countUses() {
    if (Step.Same)
      return Step.New.clear();
    SmallVector<Register, 8> Open = {Step.Result};
    SmallDenseSet<Register, 8> Needed = {Step.Result};
    while (!Open.empty())
      for (Register Operand : Step.New.find(Open.pop_back_val())->second.Operands) {
        ++Step.Uses[Operand];
        if (Step.New.contains(Operand) && Needed.insert(Operand).second)
          Open.push_back(Operand);
      }
    Step.New.remove_if(
        [&](const auto &New) { return !Needed.contains(New.first); });
  }

  NewOperation make(Node N) {
    NewOperation New{NewOperation::Constant};
    New.Number = N->Number;
    if (N->Kind == SelectNode::Constant)
      return New;
    New.Kind = NewOperation::Operation;
    New.Op = N->Op;
    New.Memory = N->Memory;
    SmallVector<int64_t, 3> Numbers;
    for (Node Child : N->Children) {
      // A branch keeps its target.
      if (Child->Kind == SelectNode::Label)
        continue;
      bool IsAddress = infoOf(New.Op).AccessesMemory && New.Operands.empty();
      Register Operand = registerOf(Child, IsAddress ? p0 : s32);
      New.Operands.push_back(Operand);
      if (std::optional<int64_t> Number = numberOf(Operand))
        Numbers.push_back(*Number);
    }
    if (!Numbers.empty() && Numbers.size() == New.Operands.size())
      if (std::optional<int64_t> Number = fold(New.Op, Numbers)) {
        New = {NewOperation::Constant};
        New.Number = *Number;
      }
    return New;
  }

  /// The number of a constant. LLVM's builder does not look through copies either.
  std::optional<int64_t> numberOf(Register Reg) const {
    if (auto New = Step.New.find(Reg); New != Step.New.end()) {
      if (New->second.Kind != NewOperation::Constant)
        return std::nullopt;
      return New->second.Number;
    }
    const MachineInstr *Def = Reg.isVirtual() ? MRI.getVRegDef(Reg) : nullptr;
    if (!Def || Def->getOpcode() != TargetOpcode::G_CONSTANT ||
        MRI.getType(Reg).isPointer())
      return std::nullopt;
    return Def->getOperand(1).getCImm()->getSExtValue();
  }
};

/// The key of an operation that LLVM's builder can use again.
std::optional<OperationKey> keyOf(const MachineInstr &MI,
                                  const MachineRegisterInfo &MRI,
                                  const GISelCSEInfo &CSE) {
  if (!CSE.shouldCSE(MI.getOpcode()) || MI.getFlags() || MI.getNumExplicitDefs() != 1 ||
      !MRI.getRegClassOrRegBank(MI.getOperand(0).getReg()).isNull())
    return std::nullopt;
  OperationKey Key;
  for (const MachineOperand &Operand : MI.uses()) {
    if (Operand.isReg())
      Key.push_back(Operand.getReg().id());
    else if (Operand.isImm())
      Key.push_back(Operand.getImm());
    else if (Operand.isCImm() && Operand.getCImm()->getBitWidth() <= 32)
      Key.push_back(Operand.getCImm()->getSExtValue());
    else
      return std::nullopt;
  }
  return complete(std::move(Key), *MI.getParent(), MI.getOpcode(),
                  MRI.getType(MI.getOperand(0).getReg()));
}

/// The only register that MI writes, or none.
Register resultOf(const MachineInstr &MI) {
  if (MI.getNumExplicitDefs() != 1)
    return Register();
  Register Reg = MI.getOperand(0).getReg();
  return Reg.isVirtual() ? Reg : Register();
}

/// Whether MI goes away if nobody reads its result. Phis can need each other in a circle,
/// so they do not count.
bool isValue(const MachineInstr &MI) {
  return resultOf(MI) && !MI.isPHI() && MI.wouldBeTriviallyDead();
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

SmallVector<Register, 4> registersIn(const MachineInstr &MI) {
  SmallVector<Register, 4> Registers;
  for (const MachineOperand &Operand : MI.uses())
    if (Operand.isReg() && Operand.getReg().isVirtual())
      Registers.push_back(Operand.getReg());
  return Registers;
}

/// Whether a tree can contain the operation that calculates Reg. If not, its price does not
/// depend on who else uses Reg: the tree only reads the register.
bool canBeContained(const MachineRegisterInfo &MRI, Register Reg) {
  const MachineInstr *Def = Reg.isVirtual() ? MRI.getVRegDef(Reg) : nullptr;
  if (!Def)
    return false;
  switch (Def->getOpcode()) {
  case TargetOpcode::G_CONSTANT:
  case TargetOpcode::G_IMPLICIT_DEF:
    return true;
  default:
    return isExpression(*Def);
  }
}

/// Calls Do for Reg and each register that only passes on its value to it.
void eachSource(const MachineRegisterInfo &MRI, ArrayRef<OperationReader> Readers,
                Register Reg, function_ref<void(Register)> Do) {
  while (Reg.isVirtual()) {
    const MachineInstr *Def = MRI.getVRegDef(Reg);
    if (!Def)
      return;
    Do(Reg);
    if (Def->getNumOperands() < 2 || !Def->getOperand(1).isReg())
      return;
    Reg = Def->getOperand(1).getReg();
    if (none_of(Readers, [&](const OperationReader &Reader) {
          return Reader.passesOn(*Def, Reg);
        }))
      return;
  }
}

/// Notes which instructions nobody needs after the step.
void removeUnneeded(const MachineRegisterInfo &MRI, PlannedStep &Step) {
  SmallVector<const MachineInstr *, 8> Open = {&Step.Old};
  Step.Gone.insert(&Step.Old);
  while (!Open.empty()) {
    for (Register Reg : registersIn(*Open.pop_back_val())) {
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
}

} // namespace

StepCosts::StepCosts(MachineFunction &MF, GISelCSEInfo &CSE,
                     GISelObserverWrapper *Observers)
    : MF(MF), MRI(MF.getRegInfo()), CSE(CSE), Observers(Observers) {}

//===-- Prices ------------------------------------------------------------===//

/// The price of an operation with these operands. If it is not known, all of them count
/// as read.
StepCosts::PriceRef StepCosts::priceOf(RuleSelector &Selector, Node N,
                                       Register Result,
                                       ArrayRef<Register> Operands) const {
  Price P;
  if (std::optional<Cost> Sum = Selector.price(N, Result, P.Read)) {
    P.Cycles = Sum->Cycles;
    P.Bytes = Sum->Bytes;
  } else {
    P.IsKnown = false;
    P.Read.assign(Operands.begin(), Operands.end());
  }
  return std::make_shared<const Price>(std::move(P));
}

/// The price of a branch, load or store.
StepCosts::PriceRef StepCosts::priceOfAccess(RuleSelector &Selector,
                                             MachineInstr &Outer,
                                             const PlannedStep *Step) const {
  const NewOperation *New = nullptr;
  if (Step && &Outer == &Step->Old)
    for (const auto &[Reg, Operation] : Step->New)
      if (isAccess(Operation))
        New = &Operation;
  SmallVector<Register, 4> Operands;
  if (New)
    Operands.assign(New->Operands.begin(), New->Operands.end());
  OperationReader Reader(Selector, MRI, OperationReader::Selecting, Step);
  auto *Access = dyn_cast<GLoadStore>(&Outer);
  if (!Access) {
    if (!New)
      Operands = {Outer.getOperand(0).getReg()};
    Node Branch = Selector.operation(RuleOp::Branch,
                                     {Reader.condition(Operands[0]),
                                      Selector.target(Outer.getOperand(1))});
    return priceOf(Selector, Branch, Register(), Operands);
  }
  bool IsStore = isa<GStore>(Outer);
  if (!New) {
    Operands = {Access->getPointerReg()};
    if (IsStore)
      Operands.push_back(Access->getReg(0));
  }
  Register Value = IsStore ? Operands[1] : Register();
  // The instruction for a place in the stack frame is always the same.
  Register Source = Reader.source(Operands[0]);
  if (!(Step && Step->New.contains(Source)) && frameAddress(MRI, Source)) {
    Price P;
    if (Value)
      P.Read.push_back(Value);
    return std::make_shared<const Price>(std::move(P));
  }
  Node N = Reader.access(New ? New->Op : accessOf(*Access).Op, Operands[0], Value,
                         &Access->getMMO());
  return priceOf(Selector, N, IsStore ? Register() : Access->getReg(0), Operands);
}

/// What it costs to have the value of Reg in this register. Operations of LLVM's that no
/// rule has cost nothing here.
StepCosts::PriceRef StepCosts::priceOfValue(RuleSelector &Selector, Register Reg,
                                            const PlannedStep *Step) const {
  auto Reads = [](ArrayRef<Register> Registers) {
    Price P;
    P.Read.assign(Registers.begin(), Registers.end());
    return std::make_shared<const Price>(std::move(P));
  };
  OperationReader Reader(Selector, MRI, OperationReader::Selecting, Step);
  if (Step) {
    if (Reg == Step->Result && Step->Same)
      return Reads(Step->Same);
    if (auto Place = Step->New.find(Reg); Place != Step->New.end()) {
      const NewOperation &New = Place->second;
      if (New.Kind == NewOperation::Freeze)
        return Reads(New.Operands);
      if (isAccess(New))
        return isValue(Step->Old)
                   ? priceOfAccess(Selector, const_cast<MachineInstr &>(Step->Old),
                                   Step)
                   : Reads({});
      return priceOf(Selector, Reader.operation(New), Reg, New.Operands);
    }
  }
  MachineInstr *Def = MRI.getVRegDef(Reg);
  if (!Def || !isValue(*Def) || (Step && Step->Gone.contains(Def)) ||
      frameAddress(MRI, Reg))
    return Reads({});
  if (isAccess(*Def))
    return priceOfAccess(Selector, *Def, Step);
  SmallVector<Register, 4> Operands = registersIn(*Def);
  switch (Def->getOpcode()) {
  case TargetOpcode::G_GLOBAL_VALUE:
  case TargetOpcode::G_BLOCK_ADDR:
  case TargetOpcode::G_JUMP_TABLE:
  case TargetOpcode::G_CONSTANT_POOL:
    return priceOf(Selector, Selector.target(Def->getOperand(1)), Reg, {});
  }
  Node N = isCopy(*Def) ? nullptr : Reader.operation(*Def);
  return N ? priceOf(Selector, N, Reg, Operands) : Reads(Operands);
}

/// The price of an instruction that is there also if nobody reads a result.
StepCosts::PriceRef StepCosts::priceOfOther(RuleSelector &Selector,
                                            MachineInstr &MI,
                                            const PlannedStep *Step) const {
  if (isAccess(MI))
    return priceOfAccess(Selector, MI, Step);
  Price P;
  P.Read = registersIn(MI);
  return std::make_shared<const Price>(std::move(P));
}

/// The price of a value in the function as it is.
StepCosts::PriceRef StepCosts::priceNow(Register Reg) const {
  MachineInstr *Def = MRI.getVRegDef(Reg);
  MachineBasicBlock &MBB = Def ? *Def->getParent() : MF.front();
  RuleSelector Selector(MBB, MBB.begin(), DebugLoc());
  return priceOfValue(Selector, Reg, nullptr);
}

//===-- What a change means for the function ------------------------------===//

/// Goes through everything whose tree contains a value of Starts. A tree has MaxDepth
/// operations below the outermost one, and constants below these, so nothing further up can
/// contain it. Only the condition of a `select` starts again with this number, which
/// FollowsConditions respects. Each of Readers sees the function in another way.
StepCosts::Region StepCosts::regionOf(ArrayRef<Register> Starts,
                                      ArrayRef<OperationReader> Readers,
                                      bool FollowsConditions) const {
  Region R;
  // How many operations each value is above the nearest start.
  DenseMap<Register, unsigned> Levels;
  SmallVector<std::pair<Register, unsigned>, 16> Open;
  auto Reach = [&](Register Reg, unsigned Level) {
    auto [Place, IsNew] = Levels.try_emplace(Reg, Level);
    if (!IsNew && Place->second <= Level)
      return;
    Place->second = Level;
    Open.push_back({Reg, Level});
  };
  for (Register Reg : Starts)
    Reach(Reg, 0);
  for (unsigned I = 0; I < Open.size(); ++I) {
    auto [Reg, Level] = Open[I];
    // Later there is a shorter way.
    if (Levels.lookup(Reg) < Level || Level == MaxDepth + 1)
      continue;
    for (MachineOperand &Use : MRI.use_nodbg_operands(Reg)) {
      MachineInstr &User = *Use.getParent();
      bool PassesOn = any_of(Readers, [&, Reg = Reg](const OperationReader &Reader) {
        return Reader.passesOn(User, Reg);
      });
      if (PassesOn || isExpression(User)) {
        bool StartsAgain = FollowsConditions &&
                           User.getOpcode() == TargetOpcode::G_SELECT &&
                           Use.getOperandNo() == 1;
        Register Outer = resultOf(User);
        R.Values.insert(Outer);
        Reach(Outer, PassesOn ? Level : StartsAgain ? 0 : Level + 1);
      } else if (isAccess(User)) {
        if (isValue(User))
          R.Values.insert(resultOf(User));
        else
          R.Others.insert(&User);
      }
    }
  }
  return R;
}

/// How C changes the cost, with the values that become needed or stop to be.
///
/// First everything new is added, and then everything old goes away. So each value begins
/// and stops to be needed at most once, and the time does not depend on their order.
StepCosts::Outcome
StepCosts::follow(const Changes &C,
                  function_ref<PriceRef(Register)> PriceAfter) {
  Outcome O;
  SmallVector<Register, 16> Open;
  auto WasNeeded = [&](Register Reg) { return Readers.lookup(Reg) > 0; };
  auto IsNeeded = [&](Register Reg) {
    return int(Readers.lookup(Reg)) + O.Readers.lookup(Reg) > 0;
  };
  /// Whether the sum has the price of Reg now.
  auto IsCounted = [&](Register Reg) {
    auto Place = O.Values.find(Reg);
    return Place == O.Values.end() ? WasNeeded(Reg) : Place->second != nullptr;
  };
  auto Add = [&](const Price &P, int Sign) {
    O.Cycles += Sign * int64_t(P.Cycles);
    O.Bytes += Sign * int64_t(P.Bytes);
    for (Register Reg : P.Read)
      if (Reg.isVirtual()) {
        O.Readers[Reg] += Sign;
        Open.push_back(Reg);
      }
  };
  auto Know = [&](const PriceRef &P) { O.IsKnown &= P->IsKnown; };

  SmallVector<PriceRef, 8> Old(C.Lost.begin(), C.Lost.end());
  for (const PriceRef &P : C.Gained)
    Add(*P, 1);
  for (Register Reg : C.Values) {
    if (!WasNeeded(Reg))
      continue;
    Old.push_back(Values.lookup(Reg));
    PriceRef New = PriceAfter(Reg);
    O.Values[Reg] = New;
    Add(*New, 1);
  }
  while (!Open.empty()) {
    Register Reg = Open.pop_back_val();
    if (IsCounted(Reg))
      continue;
    bool IsChanged = C.Values.contains(Reg);
    if (!IsChanged && !Values.contains(Reg))
      Values[Reg] = priceNow(Reg);
    PriceRef New = IsChanged ? PriceAfter(Reg) : Values.lookup(Reg);
    O.Values[Reg] = New;
    Add(*New, 1);
  }

  for (const PriceRef &P : Old)
    Add(*P, -1);
  while (!Open.empty()) {
    Register Reg = Open.pop_back_val();
    if (IsNeeded(Reg) || !IsCounted(Reg))
      continue;
    auto Place = O.Values.find(Reg);
    PriceRef P = Place == O.Values.end() ? Values.lookup(Reg) : Place->second;
    O.Values[Reg] = nullptr;
    Add(*P, -1);
  }

  // Unknown prices only matter where something changes.
  for_each(C.Lost, Know);
  for_each(C.Gained, Know);
  for (const auto &[Reg, New] : O.Values) {
    bool IsChanged = C.Values.contains(Reg);
    if (WasNeeded(Reg) && (IsChanged || !New))
      Know(Values.lookup(Reg));
    if (New && (IsChanged || !WasNeeded(Reg)))
      Know(New);
  }
  return O;
}

//===-- The function as it is ---------------------------------------------===//

void StepCosts::noteOperands(const MachineInstr &MI) {
  for (const MachineOperand &Operand : MI.operands())
    if (Operand.isReg() && Operand.getReg().isVirtual())
      (Operand.isDef() ? Redefined : Used).insert(Operand.getReg());
}

void StepCosts::forgetKey(const MachineInstr &MI) {
  auto Place = Keys.find(&MI);
  if (Place == Keys.end())
    return;
  auto Same = Equal.find(Place->second);
  Same->second.remove(const_cast<MachineInstr *>(&MI));
  if (Same->second.empty())
    Equal.erase(Same);
  Keys.erase(Place);
}

/// MI goes away, or its operands do.
void StepCosts::erasingInstr(MachineInstr &MI) {
  if (MI.isDebugInstr())
    return;
  Changed.remove(&MI);
  noteOperands(MI);
  forgetKey(MI);
  if (auto Place = Others.find(&MI); Place != Others.end()) {
    Lost.push_back(Place->second);
    Others.erase(Place);
  }
}

void StepCosts::changingInstr(MachineInstr &MI) { erasingInstr(MI); }

/// Its operands can still be missing.
void StepCosts::createdInstr(MachineInstr &MI) {
  if (!MI.isDebugInstr())
    Changed.insert(&MI);
}

void StepCosts::changedInstr(MachineInstr &MI) {
  if (!MI.isDebugInstr())
    Changed.insert(&MI);
}

/// Takes in what changed since the last question. The first time, this is everything.
void StepCosts::update() {
  if (!HasStarted) {
    HasStarted = true;
    if (Observers)
      Observers->addObserver(this);
    for (MachineBasicBlock &MBB : MF)
      for (MachineInstr &MI : MBB)
        changedInstr(MI);
  }
  for (MachineInstr *MI : Changed) {
    noteOperands(*MI);
    forgetKey(*MI);
    if (std::optional<OperationKey> Key = keyOf(*MI, MRI, CSE)) {
      Equal[*Key].insert(MI);
      Keys[MI] = std::move(*Key);
    }
  }
  if (Redefined.empty() && Used.empty() && Lost.empty())
    return;

  RuleSelector Selector(MF.front(), MF.front().begin(), DebugLoc());
  const OperationReader Reader(Selector, MRI);
  SmallVector<Register, 16> Starts(Redefined.begin(), Redefined.end());
  // A new definition can make an expression of a load, which has no entry.
  for (Register Reg : Redefined)
    Shared.erase(Reg);
  for (Register Reg : Used)
    eachSource(MRI, Reader, Reg, [&](Register Source) {
      if (!canBeContained(MRI, Source))
        return;
      bool Is = Reader.isShared(Source);
      auto [Place, IsNew] = Shared.try_emplace(Source, Is);
      if (IsNew || Place->second != Is)
        Starts.push_back(Source);
      Place->second = Is;
    });
  Region R = regionOf(Starts, Reader, /*FollowsConditions=*/true);

  Changes C;
  C.Values = std::move(R.Values);
  C.Values.insert(Redefined.begin(), Redefined.end());
  C.Lost = std::move(Lost);
  for (MachineInstr *MI : Changed)
    if (!isValue(*MI))
      R.Others.insert(MI);
  for (MachineInstr *MI : R.Others) {
    RuleSelector Own(*MI->getParent(), MI, DebugLoc());
    PriceRef &Known = Others[MI];
    if (Known)
      C.Lost.push_back(Known);
    Known = priceOfOther(Own, *MI, nullptr);
    C.Gained.push_back(Known);
  }
  DenseMap<Register, PriceRef> New;
  Outcome O = follow(C, [&](Register Reg) {
    PriceRef &P = New[Reg];
    if (!P)
      P = priceNow(Reg);
    return P;
  });
  for (Register Reg : C.Values) {
    Values.erase(Reg);
    if (auto Place = New.find(Reg); Place != New.end())
      Values[Reg] = Place->second;
  }
  for (auto [Reg, More] : O.Readers)
    Readers[Reg] += More;
  Total.first += O.Cycles;
  Total.second += O.Bytes;
  Changed.clear();
  Redefined.clear();
  Used.clear();
  Lost.clear();
}

//===-- A step ------------------------------------------------------------===//

std::optional<RuleSelector::Change>
StepCosts::changeOf(MachineInstr &MI, RuleSelector &Selector,
                    const RuleSelector::Combination &C) {
  return compare(MI, Selector, C, nullptr);
}

/// The same, and says in Last whether something changes that this does not see.
std::optional<RuleSelector::Change>
StepCosts::compare(MachineInstr &MI, RuleSelector &Selector,
                   const RuleSelector::Combination &C, LastStep *Last) {
  update();
  PlannedStep Step(MI, resultOf(MI));
  StepPlanner(Selector, MRI, CSE, Equal, Step).plan(C);
  removeUnneeded(MRI, Step);
  const OperationReader Views[] = {
      {Selector, MRI},
      {Selector, MRI, OperationReader::Selecting, &Step}};

  // Operands with more or fewer users than before. If only one user is left, it can
  // contain the value from now on, also if it is not above MI.
  SmallSetVector<Register, 8> Operands;
  for (const MachineInstr *Old : Step.Gone)
    Operands.insert_range(registersIn(*Old));
  for (const auto &Use : Step.Uses)
    Operands.insert(Use.first);
  if (Step.Same)
    Operands.insert(Step.Same);
  SmallVector<Register, 8> Starts;
  for (Register Reg : Operands)
    if (!Step.New.contains(Reg) || Reg == Step.Result)
      eachSource(MRI, Views, Reg, [&](Register Source) {
        if (canBeContained(MRI, Source) &&
            Views[0].isShared(Source) != Views[1].isShared(Source))
          Starts.push_back(Source);
      });

  if (Step.Result)
    Starts.push_back(Step.Result);

  Changes All;
  Region R = regionOf(Starts, Views, /*FollowsConditions=*/false);
  All.Values = std::move(R.Values);
  for (const auto &[Reg, New] : Step.New)
    if (Reg)
      All.Values.insert(Reg);
  if (Step.Result)
    All.Values.insert(Step.Result);

  for (const MachineInstr *Old : Step.Gone)
    if (Others.contains(Old))
      R.Others.insert(const_cast<MachineInstr *>(Old));
  for (MachineInstr *Other : R.Others) {
    All.Lost.push_back(Others.lookup(Other));
    if (Other == &MI || !Step.Gone.contains(Other))
      All.Gained.push_back(priceOfOther(Selector, *Other, &Step));
  }

  DenseMap<Register, PriceRef> New;
  Outcome O = follow(All, [&](Register Reg) {
    PriceRef &P = New[Reg];
    if (!P)
      P = priceOfValue(Selector, Reg, &Step);
    return P;
  });
  if (!O.IsKnown)
    return std::nullopt;
  if (Last) {
    Region Complete = regionOf(Starts, Views, /*FollowsConditions=*/true);
    Last->IsInCondition =
        any_of(Complete.Values,
               [&](Register Reg) { return !All.Values.contains(Reg); }) ||
        any_of(Complete.Others,
               [&](MachineInstr *Other) { return !R.Others.contains(Other); });
  }
  return RuleSelector::Change(O.Cycles, O.Bytes);
}

void StepCosts::willApply(MachineInstr &MI, RuleSelector &Selector,
                          const RuleSelector::Combination &C) {
  update();
  PlannedStep Step(MI, resultOf(MI));
  StepPlanner Planner(Selector, MRI, CSE, Equal, Step);
  Planner.plan(C);
  // LLVM knows only one of several equal operations, or none if that one has gone away.
  for (const EqualOperations::value_type *Same : Planner.Again) {
    for (MachineInstr *Other : Same->second)
      CSE.handleRemoveInst(Other);
    CSE.recordNewInstruction(Planner.choose(*Same));
  }
  if (!ChecksSteps)
    return;
  LastStep New;
  New.Rule = C.From->Name;
  std::optional<RuleSelector::Change> Planned = compare(MI, Selector, C, &New);
  if (!Planned)
    return;
  New.Planned = *Planned;
  Last = std::move(New);
}

void StepCosts::checkLastStep() {
  if (!Last)
    return;
  const RuleSelector::Change Before = Total;
  update();
  StepCosts Whole(MF, CSE, nullptr);
  Whole.update();
  if (Whole.Total != Total)
    internalError("the costs of the function are not what the steps made of them",
                  MF.getName());
  errs() << "checked " << MF.getName() << ": " << Last->Rule << ' '
         << Last->Planned.first << ' ' << Last->Planned.second << " real "
         << Total.first - Before.first << ' ' << Total.second - Before.second;
  if (Last->IsInCondition)
    errs() << " condition";
  errs() << '\n';
  Last.reset();
}
