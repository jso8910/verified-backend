#include "Rules.h"
#include "ABI.h"
#include "MCTargetDesc/Forms.h"
#include "MCTargetDesc/InternalError.h"
#include "RegisterInfo.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StableHashing.h"
#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/ADT/Twine.h"
#include "llvm/CodeGen/GlobalISel/Utils.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/RegisterBankInfo.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/Function.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/ErrorHandling.h"
#include "llvm/Support/FileSystem.h"
#include "llvm/Support/MathExtras.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/SaveAndRestore.h"
#include "llvm/Support/raw_ostream.h"
#include <algorithm>
#include <cstdlib>
#include <string>
#include <utility>
@INCLUDES@
using namespace llvm;
using namespace llvm::@ID@;

namespace {
#include "@TABLE@"

cl::opt<std::string> TestFile("@NAME@-test-rules", cl::Hidden,
                              cl::desc("File with constants for each rule"));
cl::opt<std::string>
    PreferredRule("@NAME@-test-preferred-rule", cl::Hidden,
                  cl::desc("Rule to try before all others, for tests"));

cl::list<std::string>
    TestCombines("@NAME@-test-combines", cl::Hidden, cl::CommaSeparated,
                 cl::desc("Names of `combine` rules to apply, for tests"));

// The options for random mixes of rules. See docs/testing.md.
cl::opt<uint64_t> Seed("@NAME@-test-seed", cl::Hidden,
                       cl::desc("Pick at random among the rules that fit"));
cl::opt<std::string>
    UsedRules("@NAME@-test-used-rules", cl::Hidden,
              cl::desc("File to append the names of all used rules to"));
TestConditions Conditions;
cl::opt<unsigned, true>
    TestRegisters("@NAME@-test-registers", cl::Hidden,
                  cl::location(Conditions.Registers),
                  cl::desc("How many registers can have values"));
cl::opt<unsigned, true>
    TestFrameBytes("@NAME@-test-frame-bytes", cl::Hidden,
                   cl::location(Conditions.FrameBytes),
                   cl::desc("Bytes to add to each stack frame"));
cl::opt<unsigned, true>
    TestReach("@NAME@-test-reach", cl::Hidden, cl::location(Conditions.Reach),
              cl::desc("How many bytes jumps and branches reach at most"));

/// How many random choices can be inside one another. After that, the normal
/// order applies. `vb generate` has checked that rewrites end with it, but in
/// another order they can lead back to each other.
constexpr unsigned MaxRandomDepth = 4;

/// The same number in every run of the compiler.
stable_hash hashOf(const SelectNode &N) {
  SmallVector<stable_hash, 8> Parts = {stable_hash(N.Kind), stable_hash(N.Op),
                                       N.Reg.id(), stable_hash(N.Number)};
  for (const SelectNode *Child : N.Children)
    Parts.push_back(hashOf(*Child));
  return stable_hash_combine(Parts);
}

/// Appends the name of a rule to the file for this, once in each run.
void noteUse(const Rule &R) {
  static SmallPtrSet<const Rule *, 32> Noted;
  if (UsedRules.empty() || !Noted.insert(&R).second)
    return;
  std::error_code Error;
  raw_fd_ostream File(UsedRules, Error, sys::fs::OF_Append);
  if (Error)
    reportFatalUsageError("cannot write " + Twine(UsedRules));
  File << R.Name << '\n';
}

/// The number that Program calculates, or nothing for an invalid shift.
std::optional<int64_t> evaluate(ArrayRef<ExprOp> Program,
                                ArrayRef<int64_t> Constants) {
  // Unsigned, because overflow wraps.
  SmallVector<uint64_t, 8> Stack;
  for (const ExprOp &Op : Program) {
    if (Op.Kind == ExprOp::Literal || Op.Kind == ExprOp::Constant) {
      Stack.push_back(Op.Kind == ExprOp::Literal ? Op.Value
                                                 : Constants[Op.Value]);
      continue;
    }
    uint64_t B = Stack.pop_back_val();
    if (Op.Kind <= ExprOp::ZeroExtend) {
      Stack.push_back(Op.Kind == ExprOp::Negate       ? -B
                      : Op.Kind == ExprOp::Not        ? ~B
                      : Op.Kind == ExprOp::SignExtend ? SignExtend64(B, Op.Value)
                                                      : B & maskTrailingOnes<uint64_t>(Op.Value));
      continue;
    }
    uint64_t A = Stack.pop_back_val();
    int64_t SignedA = A, SignedB = B;
    if ((Op.Kind == ExprOp::Shl || Op.Kind == ExprOp::Shr) && B >= 64)
      return std::nullopt;
    Stack.push_back([&]() -> uint64_t {
      switch (Op.Kind) {
      case ExprOp::Add:
        return A + B;
      case ExprOp::Sub:
        return A - B;
      case ExprOp::Mul:
        return A * B;
      case ExprOp::And:
        return A & B;
      case ExprOp::Or:
        return A | B;
      case ExprOp::Xor:
        return A ^ B;
      case ExprOp::Shl:
        return A << B;
      case ExprOp::Shr:
        return SignedA >> B;
      case ExprOp::Eq:
        return A == B;
      case ExprOp::Ne:
        return A != B;
      case ExprOp::Lt:
        return SignedA < SignedB;
      case ExprOp::Le:
        return SignedA <= SignedB;
      case ExprOp::Gt:
        return SignedA > SignedB;
      case ExprOp::Ge:
        return SignedA >= SignedB;
      case ExprOp::Both:
        return A && B;
      case ExprOp::Either:
        return A || B;
      default:
        llvm_unreachable("handled above");
      }
    }());
  }
  assert(Stack.size() == 1 && "malformed expression");
  return Stack.back();
}

bool isNumber(const StepOperand &Operand) {
  return Operand.Kind == StepOperand::Number ||
         Operand.Kind == StepOperand::Named;
}

/// The value of a Number or Named operand, or nothing if it does not fit.
std::optional<int64_t> valueOf(const FormOperand &Operand,
                               const StepOperand &Step,
                               ArrayRef<int64_t> Constants) {
  std::optional<int64_t> Number = evaluate(Step.Expr, Constants);
  if (!Number)
    return std::nullopt;
  if (Step.Kind == StepOperand::Named && Operand.Kind == FormOperand::Names) {
    std::string Text = ImmediatePrefix + std::to_string(*Number);
    const FormName *Name = find_if(
        Operand.Texts, [&](const FormName &Name) { return Text == Name.Text; });
    if (Name == Operand.Texts.end())
      return std::nullopt;
    return Name->Value;
  }
  // Numbers count modulo 2^32, but an operand may accept only one spelling.
  for (int64_t Value : {*Number, int64_t(uint32_t(*Number)),
                        int64_t(int32_t(*Number))})
    if (Operand.encode(Value))
      return Value;
  return std::nullopt;
}

/// Whether the condition holds, all numbers fit, and the ISA allows the
/// instructions with them.
bool applies(const Rule &R, ArrayRef<int64_t> Constants) {
  if (!R.Condition.empty() && !evaluate(R.Condition, Constants).value_or(0))
    return false;
  return all_of(R.Steps, [&](const RuleStep &Step) {
    const Form &F = forms()[Step.Form];
    uint64_t Known = 0, Bits = F.Bits;
    for (auto [Operand, StepOperand] : zip_equal(F.Operands, Step.Operands)) {
      if (!isNumber(StepOperand))
        continue;
      std::optional<int64_t> Value = valueOf(Operand, StepOperand, Constants);
      if (!Value)
        return false;
      Known |= Operand.insert(UINT64_MAX);
      Bits |= Operand.insert(*Operand.encode(*Value));
    }
    uint64_t Fields = 0;
    for (const FormOperand &Operand : F.Operands)
      Fields |= Operand.insert(UINT64_MAX);
    return F.allows(Bits, Fields & ~Known);
  });
}

/// Whether two slots are one operand of the rule's pseudo-instruction. Then they
/// always have the same register.
bool shareOperand(const Rule &R, unsigned A, unsigned B) {
  return A == B ||
         (R.PseudoOpcode && R.PseudoOperands[A] == R.PseudoOperands[B]);
}

/// Puts Reg in the slot, and in those that share its operand.
void setSlot(const Rule &R, unsigned Slot, Register Reg,
             MutableArrayRef<Register> Slots) {
  for (auto [Other, Place] : enumerate(Slots))
    if (shareOperand(R, Slot, Other))
      Place = Reg;
}

/// Whether every instruction that uses the slot, or one that shares its operand,
/// can name Reg.
bool allows(const Rule &R, unsigned Slot, Register Reg) {
  if (Reg.isVirtual())
    return true;
  auto IsSlot = [&](RulePlace Place) {
    return !Place.IsFixed && Place.Index != NoSlot &&
           shareOperand(R, Slot, Place.Index);
  };
  return all_of(R.Steps, [&](const RuleStep &Step) {
    return all_of(
        zip_equal(forms()[Step.Form].Operands, Step.Operands), [&](auto Pair) {
          auto &[Operand, S] = Pair;
          bool Uses = S.Kind == StepOperand::Register &&
                      (IsSlot(S.Input) || IsSlot(S.Output));
          return !Uses || any_of(Operand.Registers, [&](FormRegister Allowed) {
                   return Allowed.Register == Reg.id();
                 });
        });
  });
}

/// The register of a place, given the one in each slot. None if there is no place
/// or the slot has no register yet.
Register registerOf(RulePlace Place, ArrayRef<Register> Slots) {
  if (Place.IsFixed)
    return Register(Place.Index);
  return Place.Index == NoSlot ? Register() : Slots[Place.Index];
}

/// Whether operands that must be different registers are. Slots without a
/// register do not count.
bool keepsDistinct(const Rule &R, ArrayRef<Register> Slots) {
  return all_of(R.Steps, [&](const RuleStep &Step) {
    const Form &F = forms()[Step.Form];
    auto RegisterOf = [&](unsigned Operand) {
      const StepOperand &S = Step.Operands[Operand];
      return registerOf(F.Operands[Operand].Result >= 0 ? S.Output : S.Input,
                        Slots);
    };
    return none_of(F.Distinct, [&](std::pair<uint8_t, uint8_t> Pair) {
      Register First = RegisterOf(Pair.first);
      return First && First == RegisterOf(Pair.second);
    });
  });
}

/// Whether no instruction of the rule overwrites a value that is still needed.
/// Written and Other do not count without a register. If the register of Copied
/// is not known yet, this says no, which is always safe.
bool keepsValues(const Rule &R, ArrayRef<Register> Slots) {
  return none_of(R.Overlaps, [&](const RuleOverlap &Overlap) {
    Register Written = registerOf(Overlap.Written, Slots);
    return Written && Written == registerOf(Overlap.Other, Slots) &&
           Written != registerOf(Overlap.Copied, Slots);
  });
}

/// Whether the rule is right with these registers. LLVM's register allocator
/// ensures this for the registers that it chooses, so it matters only if a
/// register is chosen already, as in all code inserted after it.
bool keepsApart(const Rule &R, ArrayRef<Register> Slots) {
  return keepsDistinct(R, Slots) && keepsValues(R, Slots);
}

bool isTarget(const SelectNode &N) {
  return N.Kind == SelectNode::Symbol || N.Kind == SelectNode::Label;
}

bool isConstant(const SelectNode &N, int64_t Number) {
  return N.Kind == SelectNode::Constant && int32_t(N.Number) == int32_t(Number);
}

} // namespace

const RuleOpInfo &llvm::@ID@::infoOf(RuleOp Op) {
  return OperationInfo[unsigned(Op)];
}

std::optional<RuleOp> llvm::@ID@::operationOf(unsigned Opcode) {
  // These are the same for pointers.
  if (Opcode == TargetOpcode::G_PTR_ADD)
    return RuleOp::Add;
  if (Opcode == TargetOpcode::G_PTRMASK)
    return RuleOp::And;
  auto *Found = find_if(Opcodes, [&](auto &Pair) { return Pair.first == Opcode; });
  if (Found == std::end(Opcodes))
    return std::nullopt;
  return Found->second;
}

unsigned llvm::@ID@::opcodeOf(RuleOp Op) {
  return find_if(Opcodes, [&](auto &Pair) { return Pair.second == Op; })->first;
}

/// What the parts of a pattern stand for.
struct RuleSelector::Match {
  /// A bit for each pattern node whose operands are tried in the other order. The
  /// rule check refuses patterns with more than 32 nodes.
  unsigned Swaps = 0;
  SmallVector<Node, 4> Values;
  SmallVector<int64_t, 2> Constants;
  SmallVector<Node, 1> Symbols;
  SmallVector<Node, 1> Labels;
  SmallVector<MachineMemOperand *, 1> Memory;

  explicit Match(const Rule &R)
      : Values(R.NumPatternRegisters), Constants(R.NumConstants),
        Symbols(R.NumSymbols), Labels(R.NumLabels) {}
};

RuleSelector::RuleSelector(MachineBasicBlock &MBB,
                           MachineBasicBlock::iterator Position,
                           const DebugLoc &DL, uint32_t Flags)
    : MBB(MBB), Position(Position), DL(DL), Flags(Flags) {}

RuleSelector::Node RuleSelector::add(SelectNode N) {
  Nodes.push_back(std::move(N));
  return &Nodes.back();
}

RuleSelector::Node RuleSelector::value(Register Reg) {
  SelectNode N{SelectNode::Value};
  N.Reg = Reg;
  return add(std::move(N));
}

RuleSelector::Node RuleSelector::constant(int64_t Number, Register Reg,
                                          bool IsShared) {
  SelectNode N{SelectNode::Constant};
  // Rules calculate with sign-extended constants.
  N.Number = int32_t(Number);
  N.Reg = Reg;
  N.IsShared = IsShared;
  return add(std::move(N));
}

RuleSelector::Node RuleSelector::target(const MachineOperand &Operand,
                                        bool IsAddress) {
  SelectNode N{Operand.isMBB() && !IsAddress ? SelectNode::Label
                                             : SelectNode::Symbol};
  N.Target = Operand;
  return add(std::move(N));
}

RuleSelector::Node RuleSelector::operation(RuleOp Op, ArrayRef<Node> Children,
                                           ArrayRef<MachineMemOperand *> Memory,
                                           Register Reg, bool IsShared) {
  SelectNode N{SelectNode::Operation};
  N.Op = Op;
  N.Children.assign(Children.begin(), Children.end());
  N.Memory.assign(Memory.begin(), Memory.end());
  N.Reg = Reg;
  N.IsShared = IsShared;
  return add(std::move(N));
}

bool RuleSelector::match(const Rule &R, unsigned Index, Node N, Match &M) {
  const PatternNode &P = R.Pattern[Index];
  switch (P.Kind) {
  case PatternNode::Operation: {
    bool Swap = M.Swaps >> Index & 1;
    SmallVector<Node, 3> Children;
    if (N->Kind == SelectNode::Operation && N->Op == P.Op) {
      Children = N->Children;
    } else if (Swap) {
      // Tried without swapping.
      return false;
    } else if (N->Kind == SelectNode::Operation &&
               infoOf(N->Op).Swapped == P.Op) {
      Children = N->Children;
      Swap = true;
    } else if (P.Op == RuleOp::Add && !isTarget(*N) &&
               R.Pattern[P.FirstChild + 1].Kind == PatternNode::Constant) {
      // Any address can have an offset of 0.
      Children = {N, constant(0)};
    } else {
      return false;
    }
    if (Swap)
      std::swap(Children[0], Children[1]);
    append_range(M.Memory, N->Memory);
    for (auto [I, Child] : enumerate(Children))
      if (!match(R, P.FirstChild + I, Child, M))
        return false;
    return true;
  }
  case PatternNode::Register: {
    if (isTarget(*N) && !N->Reg)
      return false;
    if (N->Op == RuleOp::Add && N->Kind == SelectNode::Operation && !N->Reg &&
        isConstant(*N->Children[1], 0))
      N = N->Children[0];
    Node &Value = M.Values[P.Index];
    if (!Value)
      Value = N;
    return Value == N || (N->Reg && Value->Reg == N->Reg) ||
           (N->Kind == SelectNode::Constant && isConstant(*Value, N->Number));
  }
  case PatternNode::Fixed:
    return N->Reg == Register(P.Index);
  case PatternNode::Constant:
    M.Constants[P.Index] = N->Number;
    return N->Kind == SelectNode::Constant;
  case PatternNode::Literal:
    return isConstant(*N, P.Value);
  case PatternNode::Symbol:
    M.Symbols[P.Index] = N;
    return N->Kind == SelectNode::Symbol;
  case PatternNode::Label:
    M.Labels[P.Index] = N;
    return N->Kind == SelectNode::Label;
  case PatternNode::Computed:
    break;
  }
  llvm_unreachable("not in a pattern");
}

/// Whether all uses of a value in the rule's replacement must get the same number.
///
/// A proof gives a value one number for all its uses. If each use calculated the
/// value again, they could choose different rules, and these can disagree where
/// the result is undefined, as for a shift by 40. Such a value matters although
/// LLVM's `select` does not choose it, because the replacement may calculate
/// with it. A constant can stay one: every rule sees the same number.
///
/// `select` is the only operation with a defined result for an undefined operand.
/// So if the pattern has one, a value matters also with a single use: a rule that
/// takes it into its instructions, together with the operation around it, may give
/// any number, where the replacement relies on `x & 0`, for example.
static bool needsOneValue(const Rule &R, unsigned Index,
                          const SelectNode &Value) {
  bool HasSelect = any_of(R.Pattern, [](const PatternNode &P) {
    return P.Kind == PatternNode::Operation && P.Op == RuleOp::Select;
  });
  auto Uses = count_if(R.Replacement, [&](const PatternNode &P) {
    return P.Kind == PatternNode::Register && P.Index == Index;
  });
  return Uses >= (HasSelect ? 1 : 2) && Value.Kind != SelectNode::Constant;
}

bool RuleSelector::shareValues(const Rule &R, Match &M) {
  for (auto [Index, Value] : enumerate(M.Values)) {
    if (!needsOneValue(R, Index, *Value))
      continue;
    // Operations from another replacement have no register yet.
    Register Reg = Value->Reg;
    if (!Reg) {
      Reg = newRegister();
      if (!Reg || !select(Value, Reg))
        return false;
    }
    Value = value(Reg);
  }
  return true;
}

RuleSelector::Node RuleSelector::replacement(const Rule &R, unsigned Index,
                                             const Match &M) {
  const PatternNode &P = R.Replacement[Index];
  switch (P.Kind) {
  case PatternNode::Operation: {
    SmallVector<Node, 3> Children;
    for (unsigned I = 0; I < P.NumChildren; ++I)
      Children.push_back(replacement(R, P.FirstChild + I, M));
    if (infoOf(P.Op).AccessesMemory)
      return operation(P.Op, Children, M.Memory);
    return operation(P.Op, Children);
  }
  case PatternNode::Register:
    return M.Values[P.Index];
  case PatternNode::Fixed:
    return value(Register(P.Index));
  case PatternNode::Constant:
    return constant(M.Constants[P.Index]);
  case PatternNode::Literal:
    return constant(P.Value);
  case PatternNode::Computed:
    return constant(evaluate(P.Number, M.Constants).value());
  case PatternNode::Symbol:
    return M.Symbols[P.Index];
  case PatternNode::Label:
    return M.Labels[P.Index];
  }
  llvm_unreachable("covered switch");
}

bool RuleSelector::covers(RuleOp Op) {
  return any_of(RulesByOperation[unsigned(Op)], [](uint16_t Index) {
    const Rule &R = Rules[Index];
    return !R.Into && R.Condition.empty() &&
           all_of(drop_begin(R.Pattern), [](const PatternNode &P) {
             return P.Kind == PatternNode::Register;
           }) &&
           R.NumPatternRegisters + 1u == R.Pattern.size();
  });
}

RuleSelector::Node RuleSelector::opposite(Node Comparison) {
  return operation(infoOf(Comparison->Op).Opposite, Comparison->Children);
}

bool RuleSelector::branch(Node Condition, MachineBasicBlock &True,
                          MachineBasicBlock &False) {
  auto Branch = [&](Node Condition, MachineBasicBlock &Target) {
    Node Label = target(MachineOperand::CreateMBB(&Target));
    return applyRules(operation(RuleOp::Branch, {Condition, Label}),
                      Register());
  };
  MachineBasicBlock *Rest = &False;
  if (!Branch(Condition, True)) {
    if (!Branch(opposite(Condition), False))
      return false;
    Rest = &True;
  }
  if (!MBB.isLayoutSuccessor(Rest))
    BuildMI(MBB, Position, DL,
            MBB.getParent()->getSubtarget().getInstrInfo()->get(JUMP))
        .addMBB(Rest);
  return true;
}

/// Leaves a select to @ID@TargetLowering, which can create blocks.
bool RuleSelector::selectByBranch(Node N, Register Result) {
  Node Condition = N->Children[0];
  SmallVector<MachineOperand, 5> Operands = {
      MachineOperand::CreateImm(unsigned(Condition->Op))};
  for (Node Value : {N->Children[1], N->Children[2], Condition->Children[0],
                     Condition->Children[1]}) {
    if (Operands.size() > 2 && Value->Kind == SelectNode::Constant) {
      Operands.push_back(MachineOperand::CreateImm(Value->Number));
      continue;
    }
    Register Reg = Value->Reg;
    if (!Reg && !select(Value, Reg = newRegister()))
      return false;
    Operands.push_back(MachineOperand::CreateReg(Reg, /*isDef=*/false));
  }
  const TargetSubtargetInfo &STI = MBB.getParent()->getSubtarget();
  BuildMI(MBB, Position, DL, STI.getInstrInfo()->get(P_SELECT), Result)
      .add(Operands);
  MachineRegisterInfo &MRI = MBB.getParent()->getRegInfo();
  for (const MachineOperand &Operand : Operands)
    if (Operand.isReg())
      RegisterBankInfo::constrainGenericRegister(Operand.getReg(), GPRRegClass,
                                                 MRI);
  return RegisterBankInfo::constrainGenericRegister(Result, GPRRegClass, MRI);
}

bool RuleSelector::select(Node N, Register Result) {
  if (N->Kind == SelectNode::Value)
    N = operation(RuleOp::Copy, N);
  else if (N->Kind != SelectNode::Operation)
    N = operation(RuleOp::Value, N);
  if (applyRules(N, Result))
    return true;

  if (IsCopying)
    return false;
  if (N->Op == RuleOp::Copy) {
    // An instruction that copies may not be able to name a register such as the
    // stack pointer, where one that adds can.
    IsCopying = true;
    bool Done =
        applyRules(operation(RuleOp::Add, {N->Children[0], constant(0)}),
                   Result);
    IsCopying = false;
    if (Done)
      return true;
  }
  if (isComparison(N->Op)) {
    Register Opposite = newRegister();
    if (applyRules(opposite(N), Opposite))
      return select(operation(RuleOp::Xor, {value(Opposite), constant(1)}),
                    Result);
    return select(operation(RuleOp::Select, {N, constant(1), constant(0)}),
                  Result);
  }
  if (N->Op == RuleOp::Select)
    return applyRules(operation(RuleOp::Select,
                                {opposite(N->Children[0]), N->Children[2],
                                 N->Children[1]}),
                      Result) ||
           selectByBranch(N, Result);
  // Perhaps only a copy can write the result's register.
  if (!Result.isPhysical())
    return false;
  Register Value = newRegister();
  return Value && select(N, Value) && select(value(Value), Result);
}

bool RuleSelector::keepsOthers(const Rule &R) const {
  const MachineRegisterInfo &MRI = MBB.getParent()->getRegInfo();
  // LLVM does not record where reserved registers are in use.
  return all_of(R.Changes, [&](MCPhysReg Reg) {
    return InUse && !MRI.isReserved(Reg) && InUse->available(Reg);
  });
}

bool RuleSelector::changes(Register Reg) {
  return any_of(Rules, [&](const Rule &R) {
    return is_contained(R.Changes, Reg.id());
  });
}

const TestConditions &llvm::@ID@::testConditions() { return Conditions; }

/// The random choice depends only on the seed, the function, and what to select
/// with which registers. So `fits` gets the same order as the real selection
/// later, which can be at another place in the function.
///
/// If only some registers are free, the normal order stays. A random rule could
/// need more than there are, and the compiler finds that out too late.
bool RuleSelector::isRandom() const {
  return Seed.getNumOccurrences() && RandomDepth < MaxRandomDepth &&
         (MakesRegisters || Free.empty());
}

void RuleSelector::shuffle(MutableArrayRef<uint16_t> Order, Node N,
                           Register Result) const {
  stable_hash Place =
      stable_hash_combine(Seed, stable_hash_name(MBB.getParent()->getName()),
                          hashOf(*N), Result.id());
  llvm::sort(Order, [&](uint16_t A, uint16_t B) {
    return std::pair(stable_hash_combine(Place, A), A) <
           std::pair(stable_hash_combine(Place, B), B);
  });
}

std::optional<bool> RuleSelector::firstMatch(
    const Rule &R, Node N, function_ref<std::optional<bool>(Match &)> Apply) {
  unsigned Commuting = 0;
  for (auto [I, P] : enumerate(R.Pattern))
    if (P.Kind == PatternNode::Operation && infoOf(P.Op).Commutes)
      Commuting |= 1u << I;
  // Goes through all subsets of the operations that commute.
  unsigned Swaps = 0;
  do {
    Match M(R);
    M.Swaps = Swaps;
    Swaps = (Swaps - Commuting) & Commuting;
    if (match(R, 0, N, M) && applies(R, M.Constants))
      if (std::optional<bool> Done = Apply(M))
        return Done;
  } while (Swaps);
  return std::nullopt;
}

std::optional<bool> RuleSelector::apply(const Rule &R, Match &M,
                                        Register Result, bool IsRandom) {
  if (R.IsRewrite) {
    bool Done = shareValues(R, M) && select(replacement(R, 0, M), Result);
    // Without free registers, another rule may still fit.
    if (!Done && IsRandom && !IsTrial && !MakesRegisters)
      return std::nullopt;
    if (Done && !IsTrial)
      noteUse(R);
    return Done;
  }
  // Those that are known already. Other values are copied or calculated.
  SmallVector<Register, 8> Slots(R.NumSlots);
  for (auto [Slot, Value] : enumerate(M.Values))
    if (Value->Reg && allows(R, Slot, Value->Reg))
      Slots[Slot] = Value->Reg;
  bool HasNoRegister = !MakesRegisters && Free.empty();
  // The real selection may have registers, and then takes this rule.
  bool EndsTrial = IsTrial && Seed.getNumOccurrences();
  if ((IsCopying || HasNoRegister) &&
      is_contained(ArrayRef(Slots).take_front(M.Values.size()), Register())) {
    if (EndsTrial)
      return false;
    return std::nullopt;
  }
  if (R.ResultSlot != NoSlot)
    setSlot(R, R.ResultSlot, Result, Slots);
  if (!keepsApart(R, Slots))
    return std::nullopt;
  if (HasNoRegister && is_contained(Slots, Register())) {
    if (EndsTrial)
      return false;
    return std::nullopt;
  }
  if (IsTrial)
    return true;
  noteUse(R);
  return emit(R, M, Slots);
}

bool RuleSelector::applyRules(Node N, Register Result) {
  SmallVector<uint16_t> Ordered(RulesByOperation[unsigned(N->Op)]);
  bool IsRandom = isRandom();
  if (IsRandom)
    shuffle(Ordered, N, Result);
  SaveAndRestore Depth(RandomDepth, RandomDepth + 1);
  if (!PreferredRule.empty())
    std::stable_partition(
        Ordered.begin(), Ordered.end(), [](uint16_t Index) {
          return Rules[Index].Name == StringRef(PreferredRule);
        });
  for (uint16_t Index : Ordered) {
    const Rule &R = Rules[Index];
    // Nothing would expand a pseudo-instruction any more.
    if (IsExpanded && (R.PseudoOpcode || !keepsOthers(R)))
      continue;
    if (R.Into ? Result != Register(R.Into)
               : R.ResultSlot != NoSlot && !allows(R, R.ResultSlot, Result))
      continue;
    if (Result == Register(StackPointer) && !R.MovesSP)
      continue;
    std::optional<bool> Done = firstMatch(
        R, N, [&](Match &M) { return apply(R, M, Result, IsRandom); });
    if (Done)
      return *Done;
  }
  return false;
}

/// Whether a `combine` rule applies. Nothing compares the costs of both sides yet,
/// so only those do that a test names.
static bool isOn(const Rule &R) {
  static const bool AreKnown = all_of(TestCombines, [](StringRef Name) {
    return any_of(Combines, [&](const Rule &R) { return Name == R.Name; });
  });
  if (!AreKnown)
    reportFatalUsageError("unknown `combine` rule in " +
                          Twine(TestCombines.ArgStr));
  return is_contained(TestCombines, R.Name);
}

std::optional<RuleSelector::Combination>
RuleSelector::combine(Node N, function_ref<Register(Node)> Freeze) {
  for (uint16_t Index : CombinesByOperation[unsigned(N->Op)]) {
    const Rule &R = Combines[Index];
    if (!isOn(R))
      continue;
    Node Result = nullptr;
    firstMatch(R, N, [&](Match &M) {
      for (auto [Index, Value] : enumerate(M.Values))
        if (needsOneValue(R, Index, *Value))
          Value = value(Freeze(Value));
      Result = replacement(R, 0, M);
      return true;
    });
    if (!Result)
      continue;
    noteUse(R);
    return Combination{R.Name, Result};
  }
  return std::nullopt;
}

bool RuleSelector::fits(Node N, Register Result) {
  SaveAndRestore Trial(IsTrial, true), NoVirtual(MakesRegisters, false);
  SmallVector<Register, 16> Kept;
  std::swap(Free, Kept);
  bool Fits = select(N, Result);
  std::swap(Free, Kept);
  return Fits;
}

bool RuleSelector::selectAsTried(Node N, Register Result) {
  if (!Seed.getNumOccurrences() || !MakesRegisters)
    return select(N, Result);
  const MachineRegisterInfo &MRI = MBB.getParent()->getRegInfo();
  bool Fits = fits(N, Result);
  unsigned Before = MRI.getNumVirtRegs();
  bool Done = select(N, Result);
  if (Fits && (!Done || MRI.getNumVirtRegs() != Before))
    reportFatalUsageError("fits and select choose different rules");
  return Done;
}

Register RuleSelector::newRegister() {
  if (MakesRegisters) {
    MachineFunction &MF = *MBB.getParent();
    if (MF.getProperties().hasNoVRegs())
      internalError("a rule needs another register after register allocation",
                    MF.getName());
    return MF.getRegInfo().createVirtualRegister(&GPRRegClass);
  }
  if (Free.empty())
    return Register();
  Register Reg = Free.front();
  Free.erase(Free.begin());
  return Reg;
}

bool RuleSelector::fillSlot(const Rule &R, unsigned Slot,
                            MutableArrayRef<Register> Slots) {
  if (MakesRegisters) {
    setSlot(R, Slot, newRegister(), Slots);
    return true;
  }
  auto *Found = find_if(Free, [&](Register Reg) {
    setSlot(R, Slot, Reg, Slots);
    // A free register is not one of the operands, but it can be the result's,
    // or a second one that a condition of the rule excludes.
    return allows(R, Slot, Reg) && keepsApart(R, Slots);
  });
  if (Found == Free.end())
    return false;
  Free.erase(Found);
  return true;
}

bool RuleSelector::emit(const Rule &R, const Match &M,
                        MutableArrayRef<Register> Slots) {
  for (unsigned Slot = 0; Slot < R.NumSlots; ++Slot) {
    if (Slots[Slot])
      continue;
    if (!fillSlot(R, Slot, Slots))
      return false;
    if (Slot >= M.Values.size())
      continue;
    Node N = M.Values[Slot];
    if (!select(N->Reg ? value(N->Reg) : N, Slots[Slot]))
      return false;
  }
  if (!R.PseudoOpcode) {
    for (const RuleStep &Step : R.Steps)
      emitStep(Step, Slots, M);
    return true;
  }

  const MCInstrDesc &Desc =
      MBB.getParent()->getSubtarget().getInstrInfo()->get(R.PseudoOpcode);
  SmallVector<MachineOperand, 8> Operands(Desc.getNumOperands(),
                                          MachineOperand::CreateImm(0));
  for (auto [Operand, Reg] : zip_equal(R.PseudoOperands, Slots))
    Operands[Operand] =
        MachineOperand::CreateReg(Reg, Operand < Desc.getNumDefs());
  auto *Next = Operands.begin() + Desc.getNumDefs() + R.NumPatternRegisters;
  *Next++ = MachineOperand::CreateImm(&R - Rules.begin());
  for (int64_t Constant : M.Constants)
    *Next++ = MachineOperand::CreateImm(Constant);
  for (Node Symbol : concat<const Node>(M.Symbols, M.Labels))
    *Next++ = *Symbol->Target;
  insert(Desc, Operands, M.Memory, R.Changes);
  return true;
}

void RuleSelector::emitStep(const RuleStep &Step, ArrayRef<Register> Slots,
                            const Match &M) {
  MachineFunction &MF = *MBB.getParent();
  const Form &F = forms()[Step.Form];
  const MCInstrDesc &Desc =
      MF.getSubtarget().getInstrInfo()->get(F.Opcode);
  SmallVector<MachineOperand, 8> Operands(Desc.getNumOperands(),
                                          MachineOperand::CreateImm(0));
  for (auto [Operand, S] : zip_equal(F.Operands, Step.Operands)) {
    if (S.Kind == StepOperand::Register) {
      if (Operand.Result >= 0)
        Operands[Operand.Result] =
            MachineOperand::CreateReg(registerOf(S.Output, Slots), /*isDef=*/true);
      if (Operand.Input >= 0)
        Operands[Operand.Input] =
            MachineOperand::CreateReg(registerOf(S.Input, Slots), /*isDef=*/false);
      continue;
    }
    MachineOperand &Result = Operands[Operand.Input];
    switch (S.Kind) {
    case StepOperand::Register:
      llvm_unreachable("handled above");
    case StepOperand::Number:
    case StepOperand::Named:
      Result.setImm(valueOf(Operand, S, M.Constants).value());
      break;
    case StepOperand::Symbol:
      Result = *M.Symbols[S.Input.Index]->Target;
      Result.setTargetFlags(S.Specifier);
      break;
    case StepOperand::Label:
      Result = *M.Labels[S.Input.Index]->Target;
      break;
    // @ID@WordPlacement replaces the value of a word by its place.
    case StepOperand::PoolNumber:
      Result.setImm(int32_t(evaluate(S.Expr, M.Constants).value()));
      break;
    case StepOperand::PoolSymbol:
      Result = *M.Symbols[S.Input.Index]->Target;
      break;
    }
  }
  // A proof shows that a word near the code is the only thing that an instruction
  // loads besides what the pattern loads. An instruction that can load such a word
  // has no other access, so it gets no memory operand: then LLVM assumes that it
  // may access anything.
  bool LoadsWord = any_of(Step.Operands, [](const StepOperand &S) {
    return S.Kind == StepOperand::PoolNumber ||
           S.Kind == StepOperand::PoolSymbol;
  });
  insert(Desc, Operands,
         LoadsWord ? ArrayRef<MachineMemOperand *>() : ArrayRef(M.Memory),
         Step.Unread);
}

/// Tells LLVM that nobody reads what MI writes to these registers. Otherwise it
/// leaves MI where it is, for example in a loop.
static void markDead(MachineInstr &MI, ArrayRef<MCPhysReg> Unread) {
  for (MachineOperand &Operand : MI.all_defs())
    if (is_contained(Unread, Operand.getReg().id()))
      Operand.setIsDead();
}

void RuleSelector::insert(const MCInstrDesc &Desc,
                          SmallVectorImpl<MachineOperand> &Operands,
                          ArrayRef<MachineMemOperand *> Memory,
                          ArrayRef<MCPhysReg> Unread) {
  MachineFunction &MF = *MBB.getParent();
  const TargetSubtargetInfo &STI = MF.getSubtarget();
  // LLVM makes tied operands the same register before register allocation.
  for (unsigned I = Desc.getNumDefs();
       I < Operands.size() && !MF.getRegInfo().isSSA(); ++I) {
    int Tied = Desc.getOperandConstraint(I, MCOI::TIED_TO);
    if (Tied < 0 || Operands[Tied].getReg() == Operands[I].getReg())
      continue;
    Register Result = Operands[Tied].getReg();
    Register Input = Operands[I].getReg();
    Operands[I].setReg(Result);
    auto Reads = [&](const MachineOperand &Operand) {
      return Operand.isReg() && Operand.isUse() && Operand.getReg() == Result;
    };
    if (count_if(Operands, Reads) > 1 || !select(value(Input), Result))
      internalError("no rule can copy a register that an instruction changes "
                    "without changing others",
                    MF.getName());
  }

  MachineInstrBuilder MI = BuildMI(MBB, Position, DL, Desc);
  MI.setMIFlags(Flags);
  for (const MachineOperand &Operand : Operands)
    MI.add(Operand);
  markDead(*MI, Unread);
  // A load can be any of the pattern's loads, and a store any of its stores. The
  // proof shows that there are no others. With several, LLVM expects each of them,
  // and with none anything.
  SmallVector<MachineMemOperand *, 1> Own;
  copy_if(Memory, std::back_inserter(Own), [&](MachineMemOperand *Access) {
    return (Access->isLoad() && Desc.mayLoad()) ||
           (Access->isStore() && Desc.mayStore());
  });
  MI.setMemRefs(Own);
  if (!MF.getProperties().hasNoVRegs())
    constrainSelectedInstRegOperands(*MI, *STI.getInstrInfo(),
                                     *STI.getRegisterInfo(),
                                     *STI.getRegBankInfo());
}

/// The rule of a pseudo-instruction with these operands, or null if it is
/// something else. The registers come before the number of the rule, and all
/// other numbers after it.
static const Rule *ruleOf(unsigned Opcode, ArrayRef<MachineOperand> Operands) {
  auto *Number =
      find_if(Operands, [](const MachineOperand &O) { return O.isImm(); });
  if (Number == Operands.end() || uint64_t(Number->getImm()) >= Rules.size())
    return nullptr;
  const Rule &R = Rules[Number->getImm()];
  return R.PseudoOpcode && R.PseudoOpcode == Opcode ? &R : nullptr;
}

static const Rule *ruleOf(const MachineInstr &MI) {
  return ruleOf(MI.getOpcode(),
                ArrayRef(MI.operands_begin(), MI.getNumExplicitOperands()));
}

unsigned RuleSelector::bytes(const MachineInstr &MI) {
  const Rule *R = ruleOf(MI);
  return R ? R->PseudoBytes : 0;
}

void RuleSelector::markUnread(MachineInstr &Branch) {
  markDead(Branch, ruleOf(Branch)->Changes);
}

bool RuleSelector::oppositeBranch(const TargetInstrInfo &TII,
                                  MutableArrayRef<MachineOperand> Branch) {
  unsigned Opcode = Branch[0].getImm();
  MutableArrayRef<MachineOperand> Operands = Branch.drop_front();
  const Rule &R = *ruleOf(Opcode, Operands);
  // The root is the branch, and its first operand is the condition. A comparison
  // inside the condition stays the same.
  const PatternNode &Condition = R.Pattern[R.Pattern[0].FirstChild];
  auto IsOpposite = [&](const Rule &Other) {
    return equal(R.Pattern, Other.Pattern,
                 [&](const PatternNode &A, const PatternNode &B) {
                   return A.Kind == B.Kind && A.FirstChild == B.FirstChild &&
                          A.NumChildren == B.NumChildren &&
                          A.Index == B.Index && A.Value == B.Value &&
                          B.Op == (&A == &Condition ? infoOf(A.Op).Opposite
                                                    : A.Op);
                 });
  };
  const MCInstrDesc &Old = TII.get(Opcode);
  unsigned NumRegisters = Old.getNumDefs() + R.NumPatternRegisters;
  SmallVector<int64_t, 2> Constants;
  for (const MachineOperand &Operand :
       Operands.slice(NumRegisters + 1, R.NumConstants))
    Constants.push_back(Operand.getImm());

  for (uint16_t Index : RulesByOperation[unsigned(RuleOp::Branch)]) {
    const Rule &Other = Rules[Index];
    if (Other.IsRewrite || !IsOpposite(Other) || !applies(Other, Constants))
      continue;
    const MCInstrDesc &New = TII.get(Other.PseudoOpcode);
    // Both use their operands in the same way, and LLVM does not expect that
    // another register changes.
    bool Fits = Other.PseudoOperands == R.PseudoOperands &&
                New.getNumDefs() == Old.getNumDefs() &&
                all_of(Other.Changes, [&](MCPhysReg Reg) {
                  return is_contained(R.Changes, Reg);
                });
    for (unsigned I = 0; Fits && I < NumRegisters; ++I) {
      Fits = New.getOperandConstraint(I, MCOI::TIED_TO) ==
             Old.getOperandConstraint(I, MCOI::TIED_TO);
      // LLVM chooses a virtual register later, and does not look again at which
      // ones the new instruction can name.
      if (Operands[I].getReg().isVirtual())
        Fits &= TII.getRegClass(New, I)->hasSubClassEq(TII.getRegClass(Old, I));
    }
    // Other can have more operands than there are.
    if (!Fits)
      continue;
    SmallVector<Register, 8> Slots;
    for (auto [Slot, Operand] : enumerate(Other.PseudoOperands)) {
      Slots.push_back(Operands[Operand].getReg());
      Fits = Fits && allows(Other, Slot, Slots.back());
    }
    // The registers were chosen for the conditions of R, and the instructions of
    // Other can have others.
    if (Fits && keepsApart(Other, Slots)) {
      // Often only the number says what the branch does.
      Branch[0].setImm(Other.PseudoOpcode);
      Operands[NumRegisters].setImm(Index);
      return true;
    }
  }
  return false;
}

static bool ruleReaches(const Rule &R, int64_t Distance) {
  // First come the copies.
  Distance -= R.PseudoBytes;
  for (const RuleStep &Step : R.Steps)
    Distance += forms()[Step.Form].Size;
  for (const RuleStep &Step : R.Steps) {
    const Form &F = forms()[Step.Form];
    for (auto [Operand, S] : zip_equal(F.Operands, Step.Operands))
      if (S.Kind == StepOperand::Label)
        return Operand.reaches(Distance);
    Distance -= F.Size;
  }
  llvm_unreachable("a branch has a label");
}

bool RuleSelector::reaches(unsigned Opcode, int64_t Distance) {
  auto IsBranch = [&](const Rule &R) { return R.PseudoOpcode == Opcode; };
  assert(any_of(Rules, IsBranch) && "not a branch of a rule");
  return all_of(make_filter_range(Rules, IsBranch), [&](const Rule &R) {
    return ruleReaches(R, Distance);
  });
}

bool RuleSelector::expand(MachineInstr &MI) {
  const Rule *R = ruleOf(MI);
  if (!R)
    return false;
  RuleSelector Selector(*MI.getParent(), MI, MI.getDebugLoc());
  SmallVector<Register, 8> Slots;
  for (uint8_t Operand : R->PseudoOperands)
    Slots.push_back(MI.getOperand(Operand).getReg());
  Match M(*R);
  unsigned Next = MI.getNumExplicitDefs() + R->NumPatternRegisters + 1;
  for (int64_t &Constant : M.Constants)
    Constant = MI.getOperand(Next++).getImm();
  for (Node &Target : concat<Node>(M.Symbols, M.Labels))
    Target = Selector.target(MI.getOperand(Next++));
  M.Memory.assign(MI.memoperands_begin(), MI.memoperands_end());
  // Before the first instruction, no other code has a value in flags. After it,
  // the rule itself can have one there.
  Selector.useOnly({});
  const TargetRegisterInfo &TRI =
      *MI.getMF()->getSubtarget().getRegisterInfo();
  Selector.useAfterExpansion(LiveRegUnits(TRI));
  for (const RuleStep &Step : R->Steps) {
    Selector.emitStep(Step, Slots, M);
    Selector.useAfterExpansion(std::nullopt);
  }
  MI.eraseFromParent();
  return true;
}

void llvm::@ID@::maybeTestRules() {
  if (TestFile.empty())
    return;
  auto File = MemoryBuffer::getFile(TestFile);
  if (!File)
    reportFatalUsageError("cannot read " + Twine(TestFile));
  // Each line has a rule's name and a value for each of its constants.
  SmallVector<StringRef> Lines;
  (*File)->getBuffer().split(Lines, '\n', /*MaxSplit=*/-1, /*KeepEmpty=*/false);
  for (StringRef Line : Lines) {
    SmallVector<StringRef, 4> Words;
    Line.split(Words, ' ');
    const Rule *R =
        find_if(Rules, [&](const Rule &R) { return R.Name == Words[0]; });
    SmallVector<int64_t, 2> Constants(Words.size() - 1);
    for (auto [Constant, Word] : zip_equal(Constants, drop_begin(Words)))
      if (Word.getAsInteger(10, Constant))
        reportFatalUsageError("not a number: " + Word);
    if (R == std::end(Rules) || R->NumConstants != Constants.size())
      reportFatalUsageError("no such rule: " + Line);
    bool Applies = applies(*R, Constants);
    outs() << Applies;
    for (const RuleStep &Step : R->Steps)
      for (auto [Operand, S] :
           zip_equal(forms()[Step.Form].Operands, Step.Operands))
        if (Applies && isNumber(S))
          outs() << ' ' << *valueOf(Operand, S, Constants);
    outs() << '\n';
  }
  outs().flush();
  std::exit(0);
}
