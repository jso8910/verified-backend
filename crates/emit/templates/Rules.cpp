#include "Rules.h"
#include "ABI.h"
#include "MCTargetDesc/Forms.h"
#include "MCTargetDesc/InternalError.h"
#include "RegisterInfo.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StableHashing.h"
#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/ADT/SmallSet.h"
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
#include <array>
#include <ctime>
#include <cstdlib>
#include <deque>
#include <string>
#include <tuple>
#include <unordered_map>
#include <utility>
#include <vector>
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

cl::opt<bool> TestCosts("@NAME@-test-costs", cl::Hidden,
                        cl::desc("Print the cost and the rules of each expression"));

/// How many steps are allowed for one expression: operations that the search looks at,
/// and rules that it tries there. Then it takes the best way so far, and searches again
/// with fewer rewrites, see Search::search. The work list has the same number.
constexpr unsigned UsualSteps = @MAX_STEPS@;
cl::opt<unsigned> MaxSteps("@NAME@-test-cost-steps", cl::Hidden, cl::init(UsualSteps),
                           cl::desc("How many steps are allowed for an expression"));
/// How many operations the search looks at inside each other. It calls itself for each of
/// them, and nobody knows how large the stack is: LLVM can be part of any program.
constexpr unsigned UsualDepth = @MAX_DEPTH@;
cl::opt<unsigned> MaxDepth("@NAME@-test-cost-depth", cl::Hidden, cl::init(UsualDepth),
                           cl::desc("How many operations inside each other are allowed"));
/// So many rewrites inside each other are not followed further. The work list has the
/// same number.
cl::opt<unsigned> MaxRewrites("@NAME@-test-cost-rewrites", cl::Hidden,
                              cl::init(@MAX_REWRITES@),
                              cl::desc("How many rewrites inside each other are allowed"));
cl::opt<bool> FailsAtLimit("@NAME@-test-cost-steps-error", cl::Hidden,
                           cl::desc("Stop if an expression needs more steps"));

cl::list<std::string>
    TestCombines("@NAME@-test-combines", cl::Hidden, cl::CommaSeparated,
                 cl::desc("Names of `combine` rules to apply, for tests"));
cl::opt<bool> ComparesNamed("@NAME@-test-compare-combines", cl::Hidden,
                            cl::desc("Apply these only if they save something"));

// The options for random mixes of rules. See docs/testing.md.
cl::opt<uint64_t> Seed("@NAME@-test-seed", cl::Hidden,
                       cl::desc("Pick at random among the rules that fit"));
/// So small that these steps, with those of LLVM's rules after them, do not reach the limit
/// of steps in Combiner.cpp by themselves, not even in the smallest functions.
cl::opt<unsigned> RandomCombines(
    "@NAME@-test-random-combines", cl::Hidden, cl::init(8),
    cl::desc("How many random steps of `combine` rules each function gets"));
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
cl::opt<bool, true>
    TestNoOffsets("@NAME@-test-no-offsets", cl::Hidden,
                  cl::location(Conditions.NoOffsets),
                  cl::desc("Tell LLVM that addresses have no offsets"));

/// How many random choices can be inside one another. After that, the cost decides.
/// Nothing is remembered for random ones, so more of them would take long.
constexpr unsigned MaxRandomDepth = 4;

/// The same number in every run of the compiler.
stable_hash hashOf(const SelectNode &N) {
  SmallVector<stable_hash, 8> Parts = {stable_hash(N.Kind), stable_hash(N.Op),
                                       N.Reg.id(), stable_hash(N.Number)};
  for (const SelectNode *Child : N.Children)
    Parts.push_back(hashOf(*Child));
  return stable_hash_combine(Parts);
}

/// Gives choices a random order, which has no state: it depends only on the seed, the
/// function, and what to write.
class RandomOrder {
  const stable_hash Place;

public:
  RandomOrder(const MachineBasicBlock &MBB, const SelectNode &N, Register Result)
      : Place(stable_hash_combine(
            Seed, stable_hash_name(MBB.getParent()->getName()), hashOf(N),
            Result.id())) {}

  /// The smallest one comes first.
  std::pair<stable_hash, unsigned> operator()(unsigned Choice) const {
    return {stable_hash_combine(Place, Choice), Choice};
  }

  void sort(SmallVectorImpl<uint16_t> &Choices) const {
    llvm::sort(Choices, [&](uint16_t A, uint16_t B) {
      return (*this)(A) < (*this)(B);
    });
  }
};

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

RuleSelector::Node RuleSelector::copyOf(Register Reg) {
  return operation(RuleOp::Copy, value(Reg));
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

bool RuleSelector::shareValues(const Rule &R, Match &M,
                               function_ref<bool(Node, Register)> Put) {
  for (auto [Index, Value] : enumerate(M.Values)) {
    if (!needsOneValue(R, Index, *Value) || Value->Kind == SelectNode::Value)
      continue;
    // Operations from another replacement have no register yet.
    Register Reg = Value->Reg ? Value->Reg : newRegister();
    if (!Reg || !Put(Value, Reg))
      return false;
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

/// The operation that calculates N.
RuleSelector::Node RuleSelector::rootOf(Node N) {
  // One that something else calculates too only has to be copied.
  if (N->Kind == SelectNode::Value || (N->Reg && N->IsShared))
    return copyOf(N->Reg);
  return N->Kind == SelectNode::Operation ? N : operation(RuleOp::Value, N);
}

/// A copy, as an addition of 0.
RuleSelector::Node RuleSelector::addition(Node Copy) {
  return operation(RuleOp::Add, {Copy->Children[0], constant(0)});
}

/// 1 minus the result of a comparison.
RuleSelector::Node RuleSelector::negated(Register Comparison) {
  return operation(RuleOp::Xor, {value(Comparison), constant(1)});
}

RuleSelector::Node RuleSelector::choice(Node Comparison) {
  return operation(RuleOp::Select, {Comparison, constant(1), constant(0)});
}

RuleSelector::Node RuleSelector::oppositeChoice(Node Choice) {
  return operation(RuleOp::Select,
                   {opposite(Choice->Children[0]), Choice->Children[2],
                    Choice->Children[1]});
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

bool RuleSelector::additionsChangeNothingElse() {
  return AdditionsChangeNothingElse;
}

bool RuleSelector::isCheapConstant(unsigned Opcode) {
  static const DenseSet<unsigned> Cheap = [] {
    SmallVector<const Rule *> Copies, Constants;
    for (RuleOp Op : {RuleOp::Value, RuleOp::Copy, RuleOp::Add})
      for (uint16_t Index : RulesByOperation[unsigned(Op)]) {
        const Rule &R = Rules[Index];
        if (R.IsRewrite || R.Steps.size() != 1 || R.PseudoOpcode || R.Into)
          continue;
        if (Op == RuleOp::Value)
          Constants.push_back(&R);
        else if (R.NumPatternRegisters == 1)
          // An addition of 0 is a copy too.
          Copies.push_back(&R);
      }
    DenseSet<unsigned> Found;
    if (Copies.empty())
      return Found;
    for (const Rule *R : Constants)
      if (all_of(Copies, [R](const Rule *Copy) {
            return R->Numbers.Cycles <= Copy->Numbers.Cycles &&
                   R->Numbers.Bytes <= Copy->Numbers.Bytes;
          }))
        Found.insert(forms()[R->Steps[0].Form].Opcode);
    return Found;
  }();
  return Cheap.contains(Opcode);
}

const TestConditions &llvm::@ID@::testConditions() { return Conditions; }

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

/// Whether a hidden option for tests names this `combine` rule.
static bool isNamed(const Rule &R) {
  static const bool AreKnown = all_of(TestCombines, [](StringRef Name) {
    return any_of(Combines, [&](const Rule &R) { return Name == R.Name; });
  });
  if (!AreKnown)
    reportFatalUsageError("unknown `combine` rule in " +
                          Twine(TestCombines.ArgStr));
  return is_contained(TestCombines, R.Name);
}

/// What the rule makes of N with this match.
RuleSelector::Combination RuleSelector::combination(const Rule &R, Node N,
                                                    Match &M) {
  Combination C{&R, nullptr, {}, {}};
  auto IsValue = [&](Node Part) {
    return any_of(M.Values, [&](Node Value) {
      return Value == Part || (Part->Reg && Value->Reg == Part->Reg);
    });
  };
  SmallVector<Node, 4> Open(N->Children.begin(), N->Children.end());
  while (!Open.empty()) {
    Node Part = Open.pop_back_val();
    if (Part->Kind != SelectNode::Operation || IsValue(Part))
      continue;
    if (Part->Reg)
      C.Covered.push_back(Part->Reg);
    append_range(Open, Part->Children);
  }
  for (auto [Index, Value] : enumerate(M.Values)) {
    if (!needsOneValue(R, Index, *Value))
      continue;
    C.Frozen.push_back({plannedRegister(), Value});
    Value = value(C.Frozen.back().first);
  }
  C.Result = replacement(R, 0, M);
  return C;
}

std::optional<RuleSelector::Combination> RuleSelector::combine(
    Node N, SmallVectorImpl<const Rule *> &RandomSteps,
    function_ref<std::optional<Change>(const Combination &)> ChangeOf) {
  std::optional<Combination> Best;
  const bool HasSeed = Seed.getNumOccurrences();
  const bool ComparesCosts = TestCombines.empty() || ComparesNamed || HasSeed;
  // Looks for the step that saves most, or for a random one.
  auto Find = [&](const RandomOrder *Random) {
    Change Least = {0, 0};
    SmallVector<uint16_t> Order(CombinesByOperation[unsigned(N->Op)]);
    if (Random)
      Random->sort(Order);
    for (uint16_t Index : Order) {
      const Rule &R = Combines[Index];
      if (TestCombines.empty() ? R.IsForTests : !isNamed(R))
        continue;
      // Otherwise a rule that fits its own result could take all random steps.
      if (Random && is_contained(RandomSteps, &R))
        continue;
      std::optional<unsigned> Swaps;
      firstMatch(R, N, [&](Match &M) -> std::optional<bool> {
        Combination C = combination(R, N, M);
        if (!ComparesCosts) {
          Best = std::move(C);
          return true;
        }
        std::optional<Change> Changed = ChangeOf(C);
        if (TestCosts) {
          errs() << "step " << MBB.getParent()->getName() << ": " << R.Name;
          if (Changed)
            errs() << ' ' << Changed->first << ' ' << Changed->second;
          errs() << '\n';
        }
        // Without a known cost, there may be no way to select the result. So this holds for
        // random steps too. They only ignore how much a step costs.
        if (!Changed)
          return std::nullopt;
        if (Random ? !Swaps || (*Random)(M.Swaps) < (*Random)(*Swaps)
                   : *Changed < Least) {
          Least = *Changed;
          Swaps = M.Swaps;
          Best = std::move(C);
        }
        return std::nullopt;
      });
      if (Best && (Random || !ComparesCosts))
        break;
    }
  };
  if (HasSeed && RandomSteps.size() < RandomCombines) {
    RandomOrder Random(MBB, *N, N->Reg);
    Find(&Random);
    if (Best)
      RandomSteps.push_back(Best->From);
  }
  // These steps end, because each one saves something.
  if (!Best)
    Find(nullptr);
  if (Best)
    noteUse(*Best->From);
  return Best;
}

//===-- The cheapest way to write an expression ---------------------------===//
//
// The same search as in crates/rules/src/compiler/cheapest.rs, for known constants. Both
// must choose the same rules, because the work list and other parts of the tool ask that
// one. It says more about each step. docs/decisions.md, "Choosing by the cost of whole
// expressions", has the order and what counts.

/// How to write one expression. This names no nodes, only the rules and how each one
/// matches, so it is right for every expression with the same description.
struct RuleSelector::Way {
  /// For the trial: a last resort that is cheaper than every rule.
  mutable bool BeatRule = false;
  enum KindTy : uint8_t {
    /// Its value is in a register already. If the result cannot be a plain copy, the
    /// only part makes it. The cost of either does not count.
    InRegister,
    /// By a rule. The parts are what each register of its pattern stands for, or, for a
    /// rewrite, those values that are calculated first and then its result.
    ByRule,
    /// A copy, as an addition of 0.
    ByAddition,
    /// A comparison, as 1 minus the opposite one.
    ByOpposite,
    /// A comparison, as a choice between 1 and 0.
    BySelect,
    /// A choice, by the opposite condition.
    ByOppositeSelect,
    /// A choice, by a branch around a copy. The parts are the four values that it needs.
    ByBranch,
    /// Through another register, and from there to the result's.
    ByCopy,
  };
  KindTy Kind = InRegister;
  const Rule *Outer = nullptr;
  /// See Match.
  unsigned Swaps = 0;
  /// Of all parts together.
  Cost Sum;
  /// In the order of their instructions.
  SmallVector<const Way *, 4> Parts;
  /// The copies that `insert` adds for the rule, in their order.
  SmallVector<const Way *, 0> Copies;
};

namespace {

/// Everything about a question to the search that decides which ways there are and what they
/// cost.
///
/// Equal descriptions must mean equal questions, because an answer is used for all questions
/// with its description. So the numbers must say without doubt which node each of them is
/// about. Whatever else a rule looks at, in `match`, `fitsRegisters`, `isThere` or its costs,
/// belongs here too. If one is missing, a rule does not fit where its way is written, or
/// another way is cheaper.
///
/// Equal questions should have equal descriptions too. Otherwise, the search does not see that
/// rewrites lead back to an open operation, and takes more steps.
using Description = std::vector<int64_t>;

struct HashOfDescription {
  size_t operator()(const Description &Parts) const {
    return hash_combine_range(Parts);
  }
};

/// The kind of a number in a Description, in its lowest bits.
enum PartTy : unsigned {
  /// How the selector works now: what it may insert, and which registers are free.
  ModePart,
  FreePart,
  NoResultPart,
  /// Its operands follow.
  OperationPart,
  /// The same node as an operation before, see isSameNode. An equal one is not enough,
  /// because a rule can name a value twice only if it is the same one. The lowest bit says
  /// whether it is read alike too. If not, the operation follows as it is read here.
  AgainPart,
  /// The operation or constant at this place of the description is in the register that the
  /// next part describes.
  WithRegisterPart,
  /// Something else uses the next part too.
  SharedPart,
  /// The next part is an addition of a constant in the program, see RuleSelector::match.
  InProgramPart,
  /// By the order in which they appear.
  VirtualPart,
  PhysicalPart,
  ConstantPart,
  SymbolPart,
  LabelPart,
  /// How many rewrites there are around it, if the limit for them matters.
  RewritesPart,
  /// An operation that is open around it, if one of them matters, see Search::descriptionHere.
  OpenPart,
};

int64_t partOf(PartTy Kind, int64_t Value = 0) {
  static_assert(OpenPart < 16);
  return Value * 16 + Kind;
}

/// Registers has those that were described before.
int64_t partOf(Register Reg, SmallVectorImpl<Register> &Registers) {
  size_t Place = find(Registers, Reg) - Registers.begin();
  if (Place == Registers.size())
    Registers.push_back(Reg);
  return Reg.isPhysical() ? partOf(PhysicalPart, Reg.id())
                          : partOf(VirtualPart, Place);
}

/// Ways that did not count only because of what is around an operation.
struct LeftOut {
  /// Whether one needed more rewrites inside each other than the limit.
  bool IsLimited = false;

  void add(const LeftOut &Other) { IsLimited |= Other.IsLimited; }
};

/// What the search depended on since it started for the innermost operation.
struct Looked {
  LeftOut Left;
  /// The most rewrites that were inside each other.
  unsigned Rewrites = 0;
  /// The places in Search::Open of the operations that a way came back to.
  SmallSet<size_t, 8> BackTo;
};

auto orderOf(const Cost &Sum) {
  return std::tuple(Sum.Cycles, Sum.Overwritten, Sum.Registers, Sum.Bytes,
                    Sum.Flags);
}

/// Everything that decides between two ways with rules. The least one is the best.
auto orderOf(const Rule &Outer, const Cost &Sum) {
  const RuleCost &C = Outer.Numbers;
  return std::tuple(orderOf(Sum), -int(C.Covered), -int(C.Fixed), C.Position);
}

Cost costOf(const Rule &R) {
  const RuleCost &C = R.Numbers;
  return {C.Cycles, C.Overwritten, C.Registers, C.Bytes, C.Flags};
}

cl::opt<std::string> TrialLastResort("@NAME@-test-last-resort", cl::Hidden, cl::init("new"));
cl::opt<bool> TrialCount("@NAME@-test-last-resort-count", cl::Hidden);
cl::opt<unsigned> TrialLess("@NAME@-test-last-resort-less", cl::Hidden, cl::init(0));

/// Lines for each process in the file $VB_TRIAL_STEPS, without any name.
struct TrialSteps {
  const char *Name;
  uint64_t Searches = 0, Sum = 0, Most = 0, Over1000 = 0, Over100000 = 0, AtLimit = 0, Bytes = 0;
  void add(uint64_t N, uint64_t B) {
    ++Searches; Sum += N; Most = std::max(Most, N); Bytes = std::max(Bytes, B);
    Over1000 += N >= 1000; Over100000 += N >= 100000; AtLimit += N > 1000000;
  }
  ~TrialSteps() {
    const char *File = getenv("VB_TRIAL_STEPS");
    if (!File || !Searches) return;
    std::error_code EC;
    raw_fd_ostream OS(File, EC, sys::fs::OF_Append);
    std::string Line;
    raw_string_ostream(Line) << Name << ' ' << Searches << ' ' << Sum << ' ' << Most << ' ' << Over1000 << ' ' << Over100000 << ' ' << AtLimit << ' ' << Bytes << ' ' << 1000 * uint64_t(clock()) / CLOCKS_PER_SEC << '\n';
    OS << Line;
  }
};
/// Whether answers inside circles are remembered.
bool TrialCircles = true;
bool trialTwice() { static const bool Is = getenv("VB_TRIAL_TWICE"); return Is; }
TrialSteps &trialSteps(bool IsOld = false) {
  static TrialSteps Old{"old"}, New{"new"}, Before{"before"};
  return IsOld ? Old : TrialCircles ? New : Before;
}
/// Searches, those at a limit before the correction, all other answers, those without a limit before.
struct TrialSame {
  uint64_t Searches = 0, Limited = 0, LimitedNow = 0, Other = 0, Wrong = 0;
  ~TrialSame() {
    const char *File = getenv("VB_TRIAL_STEPS");
    if (!File || !Searches) return;
    std::error_code EC;
    raw_fd_ostream OS(File, EC, sys::fs::OF_Append);
    std::string Line;
    raw_string_ostream(Line) << "same " << Searches << ' ' << Limited << ' ' << LimitedNow << ' ' << Other << ' ' << Wrong << " 0 0\n";
    OS << Line;
  }
};
TrialSame &trialSame() { static TrialSame T; return T; }

bool isMean() { return TrialLastResort == "mean"; }
Cost trialCost(const Rule &R) {
  Cost C = costOf(R);
  if (isMean())
    C.Cycles *= 2;
  return C;
}

/// Whether a hidden option for tests names this rule. Then it wins if it has a way.
bool isPreferred(const Rule &R) { return R.Name == StringRef(PreferredRule); }

/// The node is in a register, or something else puts it there.
bool isThere(const SelectNode &N) {
  return N.Kind == SelectNode::Value || (N.Reg && N.IsShared);
}

/// Whether a rule treats both alike wherever it finds them.
bool isSameNode(const SelectNode *A, const SelectNode *B) {
  return A == B || (A->Reg && A->Reg == B->Reg);
}

/// Whether both are the same node with the same operands. The compiler reads only the outer
/// operations of an expression. So where an operation is further inside, it can have fewer
/// operations as operands, and values in registers instead.
bool isReadAlike(const SelectNode *A, const SelectNode *B) {
  if (A == B)
    return true;
  if (A->Kind != B->Kind || A->Reg != B->Reg || A->Number != B->Number)
    return false;
  return A->Kind != SelectNode::Operation ||
         (A->Reg && A->Op == B->Op &&
          equal(A->Children, B->Children, isReadAlike));
}

/// Whether no two of these are the same node.
bool areDifferent(ArrayRef<const SelectNode *> Values) {
  for (auto [Index, Value] : enumerate(Values))
    for (const SelectNode *Other : Values.drop_front(Index + 1))
      if (isSameNode(Value, Other))
        return false;
  return true;
}

using Nodes = ArrayRef<const SelectNode *>;

/// Whether two parts of the rule's replacement are the same, except for the order of
/// operands that can be swapped. The first one is that for the values A.
bool givesSame(const Rule &R, unsigned First, unsigned Second, Nodes A,
               Nodes B) {
  const PatternNode &P = R.Replacement[First], &Q = R.Replacement[Second];
  if (P.Kind != Q.Kind)
    return false;
  if (P.Kind == PatternNode::Register)
    return isSameNode(A[P.Index], B[Q.Index]);
  if (P.Kind != PatternNode::Operation)
    return P.Index == Q.Index && P.Value == Q.Value &&
           equal(P.Number, Q.Number, [](const ExprOp &X, const ExprOp &Y) {
             return X.Kind == Y.Kind && X.Value == Y.Value;
           });
  if (P.Op != Q.Op || P.NumChildren != Q.NumChildren)
    return false;
  auto IsSame = [&](unsigned Swap) {
    return all_of(seq(0u, unsigned(P.NumChildren)), [&](unsigned I) {
      return givesSame(R, P.FirstChild + I, Q.FirstChild + (I ^ Swap), A, B);
    });
  };
  // Only an offset of 0 that is the second operand is left out.
  auto IsConstant = [&](const PatternNode &Child) {
    return Child.Kind == PatternNode::Constant ||
           Child.Kind == PatternNode::Literal ||
           Child.Kind == PatternNode::Computed ||
           (Child.Kind == PatternNode::Register &&
            A[Child.Index]->Kind == SelectNode::Constant);
  };
  bool CanSwap =
      infoOf(P.Op).Commutes &&
      !(P.Op == RuleOp::Add &&
        any_of(R.Replacement.slice(P.FirstChild, P.NumChildren), IsConstant));
  return IsSame(0) || (CanSwap && IsSame(1));
}

/// Whether a rewrite gives the same for two matches with the same constants, except for
/// the order of operands. Rules match both orders, so the costs are the same. But a
/// rewrite that can follow itself, such as (eq $a $b) to (eq (xor $a $b) 0), would have
/// twice as many results each time.
bool onlySwaps(const Rule &R, Nodes A, Nodes B) {
  bool HasSameNodes = all_of(zip_equal(A, B), [](auto Pair) {
    return isSameNode(std::get<0>(Pair), std::get<1>(Pair));
  });
  // If no two names stand for one node, those that are calculated first are the same too.
  return HasSameNodes ||
         (areDifferent(A) && areDifferent(B) && givesSame(R, 0, 0, A, B));
}

/// What a choice needs in registers: both values, and what the condition compares.
std::array<const SelectNode *, 4> partsOfChoice(const SelectNode *Choice) {
  ArrayRef<const SelectNode *> Compared = Choice->Children[0]->Children;
  return {Choice->Children[1], Choice->Children[2], Compared[0], Compared[1]};
}

} // namespace

class RuleSelector::Search {
  RuleSelector &Selector;
  std::deque<Way> Ways;
  const Way Here;

  /// The best way, if there is one.
  struct Found {
    const Way *Best = nullptr;
    /// Why there may be none, see LeftOut.
    LeftOut Left = {};
    /// Whether nothing else is tried or compared, see byRules.
    bool IsFinal = false;
    /// For a branch: whether this is one with the opposite condition.
    bool IsOpposite = false;
  };

  struct Question {
    Node Root;
    Register Result;
    Description Parts;
  };

  /// An answer, which depends on nothing else than its description.
  struct Known {
    const Way *Best;
    LeftOut Left;
    /// Whether any way was left out because of the limit for rewrites.
    bool IsLimited;
    /// How many more rewrites were inside each other while looking for it.
    unsigned Rewrites;
    /// The numbers of the open operations that a way came back to, see numberOf.
    SmallVector<unsigned, 0> BackTo;
    /// Which registers are still free.
    SmallVector<Register, 0> Free;
  };

  /// An operation for which rules are being compared.
  struct OpenOperation {
    const Description *Parts;
    /// Whether its last resorts count too. Otherwise it is a last resort itself, and only
    /// rules for it count, see apply.
    bool IsWhole;
    /// See numberOf.
    std::optional<unsigned> Number = std::nullopt;
  };

  /// The outermost one first.
  SmallVector<OpenOperation, 16> Open;
  Looked Look;
  using Answers = std::unordered_map<Description, Known, HashOfDescription>;
  Answers Remembered;
  /// The number of each operation that was open, see numberOf.
  std::unordered_map<Description, unsigned, HashOfDescription> Numbers;
  /// Whether an answer is remembered only for the same open operations.
  bool HasCircles = false;
  /// How many rewrites are being followed inside each other, and at most.
  unsigned Rewrites = 0;
  unsigned MostRewrites = MaxRewrites;
  /// How many random choices are inside one another.
  unsigned RandomDepth = 0;
  unsigned Steps = 0;
  /// How many operations the search is inside of.
  unsigned Depth = 0;
  bool IsTooDeep = false;
  /// Whether a way did not count anywhere because it needs too many rewrites.
  bool HasTooManyRewrites = false;
  /// See isLimited.
  bool WasLimited = false;
  /// See hasEndedEarly.
  bool EndedEarly = false;
  /// Whether the way that takes the fewest free registers is the best.
  const bool SavesRegisters;

public:
  /// For one call of `best` or `bestBranch`: after a limit, answers that are left over can
  /// name ways that are gone, and the limit for rewrites is not the usual one any more.
  explicit Search(RuleSelector &Selector, bool SavesRegisters = false)
      : Selector(Selector), SavesRegisters(SavesRegisters) {}

  /// The best way to write N, or null.
  const Way *best(Node N, Register Result);
  /// The same for a branch. If only one with the opposite condition can be written,
  /// IsOpposite says so.
  const Way *bestBranch(Node Branch, bool &IsOpposite);
  /// Whether there can be another way that it did not find because of a limit.
  bool isLimited() const { return WasLimited; }
  /// Whether the first search ended early, so that its way is only an estimate. isOver says
  /// this only about the last one.
  bool hasEndedEarly() const { return EndedEarly; }

private:
  /// Whether it has reached a limit. Then it takes the best way so far.
  bool isOver() const { return Steps > MaxSteps || IsTooDeep; }
  bool isRandom() const;
  SmallVector<uint16_t> orderFor(const Question &Q) const;
  Found search(function_ref<Found()> Find);
  void trialCompare(const Search &Old, const Way *Before, const Way *Now, bool Differs = false);
  void restart(unsigned NewMostRewrites);
  static void print(const Way &W, raw_ostream &OS);
  Question ask(Node Root, Register Result);
  void describe(Node N, Description &Parts, SmallVectorImpl<Node> &Operations,
                SmallVectorImpl<Register> &Registers,
                SmallVectorImpl<std::pair<size_t, Register>> &Calculated);
  Found leaveOut(LeftOut Left);
  const Way *make(Way W);
  Found cheapest(Node N, Register Result);
  std::optional<Found> recall(Question &Q);
  std::optional<Found> recall(const Description &Parts);
  Description descriptionHere(const Question &Q);
  unsigned numberOf(OpenOperation &Operation);
  bool leadsBack(const Question &Q, bool IsWhole);
  Found compare(const Question &Q);
  Found orElse(Found First, ArrayRef<Register> Before,
               function_ref<Found(LeftOut)> Next);
  Found fallBack(const Question &Q, LeftOut Left);
  Found byBranch(Node Choice, LeftOut Left);
  Found branch(Node Branch, LeftOut Left);
  Found apply(const Question &Q, LeftOut Left);
  Found byRules(const Question &Q);
  Found cheapestRule(const Question &Q);
  Found insertRule(const Rule &R, const Match &M, MutableArrayRef<Register> Slots);
  bool addCopies(const Rule &R, SmallVector<Register, 8> Slots, Way &W,
                 LeftOut &Left);
  Found follow(const Rule &R, Match M, Register Result);
  bool addPart(Way &W, const Found &Part, LeftOut &Left);
};

/// Returns false if the sum does not fit into 32 bits. Then the way does not count: a sum
/// that is too small could win.
[[nodiscard]] static bool addCost(Cost &Sum, const Cost &Other) {
  bool Fits = true;
  auto Add = [&](uint32_t &To, uint32_t From) {
    To += From;
    Fits &= To >= From;
  };
  Add(Sum.Cycles, Other.Cycles);
  Add(Sum.Overwritten, Other.Overwritten);
  Add(Sum.Registers, Other.Registers);
  Add(Sum.Bytes, Other.Bytes);
  Add(Sum.Flags, Other.Flags);
  return Fits;
}

const RuleSelector::Way *RuleSelector::Search::make(Way W) {
  Ways.push_back(std::move(W));
  return &Ways.back();
}

/// Adds the next step of a way. Returns false if there is none, and Left then has the
/// reason, together with why this way was tried at all.
bool RuleSelector::Search::addPart(Way &W, const Found &Part, LeftOut &Left) {
  if (!Part.Best) {
    Left.add(Part.Left);
    return false;
  }
  Left = {};
  W.Parts.push_back(Part.Best);
  return addCost(W.Sum, Part.Best->Sum);
}

RuleSelector::Search::Found RuleSelector::Search::leaveOut(LeftOut Left) {
  Look.Left.add(Left);
  return {nullptr, Left};
}

/// Adds a node with its operands. Operations gets those that are new, and Calculated those with
/// a register, with their place in Parts.
void RuleSelector::Search::describe(
    Node N, Description &Parts, SmallVectorImpl<Node> &Operations,
    SmallVectorImpl<Register> &Registers,
    SmallVectorImpl<std::pair<size_t, Register>> &Calculated) {
  // The root is an operation, and is calculated in any case.
  bool IsRoot = Operations.empty();
  switch (N->Kind) {
  case SelectNode::Operation: {
    auto *Same =
        find_if(Operations, [&](Node Other) { return isSameNode(Other, N); });
    if (Same != Operations.end()) {
      bool IsAlike = isReadAlike(*Same, N);
      Parts.push_back(partOf(AgainPart, (Same - Operations.begin()) * 2 + IsAlike));
      if (IsAlike)
        return;
      // All other parts depend only on the register, and are there already.
    } else {
      Operations.push_back(N);
      if (N->Reg && !IsRoot) {
        if (N->IsShared)
          Parts.push_back(partOf(SharedPart));
        if (N->Op == RuleOp::Add && N->Children[1]->Kind == SelectNode::Constant)
          Parts.push_back(partOf(InProgramPart));
        Calculated.push_back({Parts.size(), N->Reg});
      }
    }
    Parts.push_back(partOf(OperationPart, unsigned(N->Op)));
    for (Node Child : N->Children)
      describe(Child, Parts, Operations, Registers, Calculated);
    return;
  }
  case SelectNode::Value:
    Parts.push_back(partOf(N->Reg, Registers));
    return;
  case SelectNode::Constant:
    if (N->IsShared)
      Parts.push_back(partOf(SharedPart));
    if (N->Reg)
      Calculated.push_back({Parts.size(), N->Reg});
    Parts.push_back(partOf(ConstantPart, N->Number));
    return;
  case SelectNode::Symbol:
    Parts.push_back(partOf(SymbolPart));
    return;
  case SelectNode::Label:
    Parts.push_back(partOf(LabelPart));
    return;
  }
}

RuleSelector::Search::Question RuleSelector::Search::ask(Node Root,
                                                         Register Result) {
  Question Q{Root, Result, {}};
  Q.Parts.reserve(16);
  // This changes later, see recall.
  Q.Parts.push_back(partOf(RewritesPart, -1));
  Q.Parts.push_back(partOf(ModePart, Selector.IsCopying |
                                         Selector.MakesRegisters << 1 |
                                         Selector.IsExpanded << 2 |
                                         Selector.InUse.has_value() << 3));
  for (Register Reg : Selector.Free)
    Q.Parts.push_back(partOf(FreePart, Reg.id()));
  SmallVector<Node, 8> Operations;
  SmallVector<Register, 8> Registers;
  SmallVector<std::pair<size_t, Register>, 8> Calculated;
  Q.Parts.push_back(Result ? partOf(Result, Registers) : partOf(NoResultPart));
  describe(Root, Q.Parts, Operations, Registers, Calculated);
  // What is calculated at one place can be a value at another one, before or after it, and a
  // rule can name both the same. The result can be in this register too.
  //
  // All other registers of operations and constants change nothing. A rule can name two
  // constants the same if they are equal. So they are left out, because a rewrite makes the
  // same ones without a register, and must be seen to lead back. But if registers can run out,
  // it matters whether there is one already.
  //
  // One case is still missing: two constants in one register do not fit an instruction whose
  // two inputs must be different registers. No rule has such an instruction.
  for (auto [Place, Reg] : Calculated) {
    if (Selector.MakesRegisters && !is_contained(Registers, Reg))
      continue;
    Q.Parts.push_back(partOf(WithRegisterPart, Place));
    Q.Parts.push_back(partOf(Reg, Registers));
  }
  return Q;
}

RuleSelector::Search::Found RuleSelector::Search::cheapest(Node N,
                                                           Register Result) {
  if (isThere(*N) && !Result.isPhysical()) {
    // LLVM joins two new registers, but not after register allocation.
    bool IsJoined = Selector.MBB.getParent()->getRegInfo().isSSA();
    if (!Result || N->Reg == Result || (N->Reg.isVirtual() && IsJoined))
      return {&Here};
    // Only a rule may copy the stack pointer.
    Found Copy = compare(
        ask(Selector.copyOf(N->Reg), Result));
    if (!Copy.Best)
      return Copy;
    Way Copied;
    Copied.Parts.push_back(Copy.Best);
    return {make(std::move(Copied))};
  }
  ++Steps;
  Question Q = ask(Selector.rootOf(N), Result);
  bool IsRandom = isRandom();
  if (!IsRandom)
    if (std::optional<Found> Answer = recall(Q))
      return *Answer;
  Looked Outside = std::exchange(Look, Looked{{}, Rewrites, {}});
  SaveAndRestore Deeper(Depth, Depth + 1);
  IsTooDeep |= Depth > MaxDepth;
  Found Answer = compare(Q);
  Looked Inside = std::exchange(Look, Outside);
  Look.Left.add(Inside.Left);
  Look.Rewrites = std::max(Look.Rewrites, Inside.Rewrites);
  SmallVector<unsigned, 0> BackTo;
  for (size_t Place : Inside.BackTo) {
    // What came back to the operation itself does not matter outside of it.
    if (Place >= Open.size())
      continue;
    Look.BackTo.insert(Place);
    BackTo.push_back(numberOf(Open[Place]));
  }
  if (IsRandom)
    return Answer;
  if (!BackTo.empty()) {
    // At a limit, the answer also depends on how many steps are left.
    if (isOver() || !TrialCircles)
      return Answer;
    // There can be a better way where not all of these are open.
    Q.Parts = descriptionHere(Q);
    HasCircles = true;
  } else if (Inside.Left.IsLimited) {
    Q.Parts.front() = partOf(RewritesPart, Rewrites);
  }
  Remembered[std::move(Q.Parts)] = {
      Answer.Best,
      Answer.Left,
      Inside.Left.IsLimited,
      Inside.Rewrites - Rewrites,
      std::move(BackTo),
      SmallVector<Register, 0>(ArrayRef(Selector.Free))};
  return Answer;
}

/// The best way from before, if it is the best one here too.
std::optional<RuleSelector::Search::Found>
RuleSelector::Search::recall(Question &Q) {
  if (std::optional<Found> Answer = recall(Q.Parts))
    return Answer;
  int64_t Before = std::exchange(Q.Parts.front(), partOf(RewritesPart, Rewrites));
  std::optional<Found> Answer = recall(Q.Parts);
  Q.Parts.front() = Before;
  if (Answer || !HasCircles)
    return Answer;
  return recall(descriptionHere(Q));
}

/// The same for one of the descriptions under which an answer can be remembered.
std::optional<RuleSelector::Search::Found>
RuleSelector::Search::recall(const Description &Parts) {
  auto Place = Remembered.find(Parts);
  if (Place == Remembered.end())
    return std::nullopt;
  const Known &K = Place->second;
  unsigned Most = Rewrites + K.Rewrites;
  // All others are for exactly so many rewrites around the operation.
  if (Parts.front() == partOf(RewritesPart, -1) && Most > MostRewrites)
    return std::nullopt;
  // If this way leads back to another open operation, it is only not cheaper than the rest of
  // it alone.
  Look.Left.IsLimited |= K.IsLimited;
  Look.Rewrites = std::max(Look.Rewrites, Most);
  if (!K.BackTo.empty())
    for (auto [Place, Operation] : enumerate(Open))
      if (is_contained(K.BackTo, numberOf(Operation)))
        Look.BackTo.insert(Place);
  Selector.Free.assign(K.Free.begin(), K.Free.end());
  return Found{K.Best, K.Left};
}

/// The description for an answer that counts only where the same operations are open, each in
/// the same way, and as many rewrites are inside each other.
///
/// The answer depends on nothing else. leadsBack asks only whether an operation is open, and not
/// in which order they were opened. The rest of the description has what the selector may do and
/// which registers are free. SavesRegisters and MostRewrites stay the same as long as answers
/// are remembered, and random choices are never remembered. That leaves the limits of steps and
/// depth, and an answer that was found after one of them is not remembered.
Description RuleSelector::Search::descriptionHere(const Question &Q) {
  SmallVector<unsigned, 16> Numbers;
  for (OpenOperation &Operation : Open)
    Numbers.push_back(numberOf(Operation));
  sort(Numbers);
  Description Parts = Q.Parts;
  Parts.front() = partOf(RewritesPart, Rewrites);
  for (unsigned Number : Numbers)
    Parts.push_back(partOf(OpenPart, Number));
  return Parts;
}

/// The number of an open operation. Each operation has two, because it can be open as a whole
/// or not.
unsigned RuleSelector::Search::numberOf(OpenOperation &Operation) {
  if (!Operation.Number) {
    auto Place = Numbers.try_emplace(*Operation.Parts, Numbers.size()).first;
    Operation.Number = 2 * Place->second + Operation.IsWhole;
  }
  return *Operation.Number;
}

/// Whether an operation is open already, so that a way with it does not count. Costs are never
/// negative, so a way that comes back to an operation that is still open is never cheaper than
/// the rest of that way alone.
///
/// The rest must be allowed where the operation was open. Where only rules count, that is not so
/// for a way with a last resort of the whole operation. So an operation can be open twice: once
/// with rules alone, and inside of that once as a whole. Never more often, so the search ends:
/// only rewrites make new operations, and their number inside each other has a limit.
bool RuleSelector::Search::leadsBack(const Question &Q, bool IsWhole) {
  auto *Same = find_if(Open, [&](const OpenOperation &Other) {
    return (Other.IsWhole || !IsWhole) && *Other.Parts == Q.Parts;
  });
  if (Same == Open.end())
    return false;
  Look.BackTo.insert(Same - Open.begin());
  return true;
}

/// Looks for the best way to write an operation, with rules and with its last resorts.
RuleSelector::Search::Found
RuleSelector::Search::compare(const Question &Q) {
  if (leadsBack(Q, /*IsWhole=*/true))
    return {};
  Open.push_back({&Q.Parts, /*IsWhole=*/true});
  SmallVector<Register, 16> Before = Selector.Free;
  Found Answer = byRules(Q);
  const Way *ByRule = Answer.Best;
  if (!Selector.IsCopying)
    Answer = orElse(Answer, Before,
                    [&](LeftOut Left) { return fallBack(Q, Left); });
  if (ByRule && Answer.Best != ByRule)
    Answer.Best->BeatRule = true;
  Answer.IsFinal = false;
  Open.pop_back();
  return Answer;
}

/// Compares the best way until now with the next last resort, which has the registers that were
/// free Before. If the first one is final, nothing is tried. It stays if both are equal.
RuleSelector::Search::Found
RuleSelector::Search::orElse(Found First, ArrayRef<Register> Before,
                             function_ref<Found(LeftOut)> Next) {
  if (First.IsFinal)
    return First;
  SmallVector<Register, 16> After = std::exchange(
      Selector.Free, SmallVector<Register, 16>(Before.begin(), Before.end()));
  Found Second = Next(First.Left);
  if (!First.Best)
    return Second;
  auto IsBetter = [&] {
    if (SavesRegisters && Selector.Free.size() != After.size())
      return Selector.Free.size() > After.size();
    return orderOf(Second.Best->Sum) < orderOf(First.Best->Sum);
  };
  if (Second.Best && IsBetter())
    return Second;
  Selector.Free = After;
  return First;
}

/// The best last resort of an operation. These have no pattern, but are always right.
RuleSelector::Search::Found
RuleSelector::Search::fallBack(const Question &Q, LeftOut Left) {
  Node N = Q.Root;
  // A way with these parts, whose costs are added.
  auto By = [&](Way::KindTy Kind, ArrayRef<const Way *> Parts,
                bool IsFinal) -> Found {
    Way W;
    W.Kind = Kind;
    LeftOut None;
    for (const Way *Part : Parts)
      if (!addPart(W, {Part}, None))
        return {};
    return {make(std::move(W)), {}, IsFinal};
  };
  auto Failed = [&](Found Answer) {
    Answer.Left.add(Left);
    return Answer;
  };
  // Perhaps only a copy can write the result's register.
  auto ThroughRegister = [&](LeftOut Why) -> Found {
    Left = Why;
    if (!Q.Result.isPhysical())
      return {nullptr, Left};
    Register Value = Selector.newRegister();
    if (!Value)
      return {nullptr, Left};
    Found First = cheapest(N, Value);
    if (!First.Best)
      return Failed(First);
    Found Second = cheapest(Selector.value(Value), Q.Result);
    return Second.Best ? By(Way::ByCopy, {First.Best, Second.Best}, false)
                       : Second;
  };
  SmallVector<Register, 16> Before = Selector.Free;
  if (N->Op == RuleOp::Copy) {
    // An instruction that copies may not be able to name a register such as the
    // stack pointer, where one that adds can.
    Selector.IsCopying = true;
    Found Answer = apply(ask(Selector.addition(N), Q.Result), Left);
    Selector.IsCopying = false;
    if (Answer.Best)
      Answer = By(Way::ByAddition, Answer.Best, Answer.IsFinal);
    // The value can be in any register already, so another copy changes nothing.
    if (N->Children[0]->Reg.isVirtual())
      return Answer;
    return orElse(Answer, Before, ThroughRegister);
  }
  if (isComparison(N->Op)) {
    Register Opposite = Selector.newRegister();
    if (!Opposite)
      return {nullptr, Left};
    Before = Selector.Free;
    Found Answer = apply(ask(Selector.opposite(N), Opposite), Left);
    if (Answer.Best) {
      Found Negated = cheapest(Selector.negated(Opposite), Q.Result);
      if (Negated.Best) {
        Answer = By(Way::ByOpposite, {Answer.Best, Negated.Best}, Answer.IsFinal);
      } else {
        Negated.Left.add(Answer.Left);
        Answer = Negated;
      }
    }
    return orElse(Answer, Before, [&](LeftOut Why) {
      Left = Why;
      Found Choice = cheapest(Selector.choice(N), Q.Result);
      return Choice.Best ? By(Way::BySelect, Choice.Best, false) : Failed(Choice);
    });
  }
  if (N->Op == RuleOp::Select) {
    Found Answer = apply(ask(Selector.oppositeChoice(N), Q.Result), Left);
    if (Answer.Best)
      Answer = By(Way::ByOppositeSelect, Answer.Best, Answer.IsFinal);
    // LLVM joins both values in a new register. It cannot do so in a certain one.
    return orElse(Answer, Before, [&](LeftOut Why) {
      return Q.Result.isPhysical() ? ThroughRegister(Why) : byBranch(N, Why);
    });
  }
  return ThroughRegister(Left);
}

/// The values that the branch needs, the branch and a copy. After register allocation, this
/// is no way: LLVM cannot insert a branch any more.
RuleSelector::Search::Found RuleSelector::Search::byBranch(Node Choice,
                                                           LeftOut Left) {
  if (!Selector.MBB.getParent()->getRegInfo().isSSA())
    return {nullptr, Left};
  Node Condition = Choice->Children[0];
  Way W;
  W.Kind = Way::ByBranch;
  SmallVector<Node, 2> Compared;
  for (auto [Index, N] : enumerate(partsOfChoice(Choice))) {
    bool IsCompared = Index >= 2;
    Node There = N;
    if (N->Kind != SelectNode::Value &&
        !(IsCompared && N->Kind == SelectNode::Constant)) {
      Register Reg = N->Reg ? N->Reg : Selector.newRegister();
      if (!Reg)
        return {nullptr, Left};
      if (!addPart(W, cheapest(N, Reg), Left))
        return {nullptr, Left};
      There = Selector.value(Reg);
    } else {
      W.Parts.push_back(nullptr);
    }
    if (IsCompared)
      Compared.push_back(There);
  }
  // LLVM inserts these later.
  SelectNode Label;
  Label.Kind = SelectNode::Label;
  Found Branch = branch(
      Selector.operation(RuleOp::Branch,
                         {Selector.operation(Condition->Op, Compared),
                          Selector.add(std::move(Label))}),
      Left);
  if (!Branch.Best)
    return Branch;
  Node Copy =
      Selector.copyOf(Selector.newVirtual());
  Found Copied = cheapest(Copy, Selector.newVirtual());
  if (!Copied.Best)
    return Copied;
  if (!addCost(W.Sum, Branch.Best->Sum) || !addCost(W.Sum, Copied.Best->Sum))
    return {};
  if (isMean())
    W.Sum.Cycles -= std::min<uint32_t>(W.Sum.Cycles, TrialLess);
  return {make(std::move(W))};
}

RuleSelector::Search::Found
RuleSelector::Search::branch(Node Branch, LeftOut Left) {
  SmallVector<Register, 16> Before = Selector.Free;
  Found First = apply(ask(Branch, Register()), Left);
  Found Answer = orElse(First, Before, [&](LeftOut Why) {
    Node Opposite = Selector.operation(
        RuleOp::Branch,
        {Selector.opposite(Branch->Children[0]), Branch->Children[1]});
    return apply(ask(Opposite, Register()), Why);
  });
  Answer.IsOpposite = Answer.Best != First.Best;
  return Answer;
}

/// The cheapest way with a rule for this very operation. The caller compares it with the last
/// resorts of the operation.
RuleSelector::Search::Found
RuleSelector::Search::byRules(const Question &Q) {
  Found Answer = cheapestRule(Q);
  // After too many steps, any way will do. And tests choose a rule to see what it does, so no
  // last resort may win there.
  Answer.IsFinal =
      Answer.Best && (isOver() || isRandom() || isPreferred(*Answer.Best->Outer));
  return Answer;
}

/// The best way for a last resort of an operation that is another one, such as the opposite
/// condition. Only rules for this very operation count, and not its own last resorts.
RuleSelector::Search::Found
RuleSelector::Search::apply(const Question &Q, LeftOut Left) {
  Found Answer;
  if (!leadsBack(Q, /*IsWhole=*/false)) {
    Open.push_back({&Q.Parts, /*IsWhole=*/false});
    Answer = byRules(Q);
    Open.pop_back();
  }
  Answer.Left.add(Left);
  return Answer;
}

/// Whether a hidden option for tests makes the choice of the next rule random.
///
/// If only some registers are free, the cost decides. A random rule could take those that
/// the rest of the expression needs. A price is always that of the cheapest way.
bool RuleSelector::Search::isRandom() const {
  return Seed.getNumOccurrences() && RandomDepth < MaxRandomDepth && !Selector.Notes &&
         (Selector.MakesRegisters || Selector.Free.empty());
}

/// The rules for an operation, in the order in which to try them. The table has them by
/// their own cost. So if the values cost nothing, the first one is the best.
///
/// A random order depends only on the seed, the function, and what to select.
SmallVector<uint16_t>
RuleSelector::Search::orderFor(const Question &Q) const {
  SmallVector<uint16_t> Order(RulesByOperation[unsigned(Q.Root->Op)]);
  if (isRandom())
    RandomOrder(Selector.MBB, *Q.Root, Q.Result).sort(Order);
  if (!PreferredRule.empty())
    std::stable_partition(Order.begin(), Order.end(), [](uint16_t Index) {
      return isPreferred(Rules[Index]);
    });
  return Order;
}

/// The cheapest way that starts with a rule for this very operation, or none.
RuleSelector::Search::Found
RuleSelector::Search::cheapestRule(const Question &Q) {
  Found Answer;
  bool IsRandom = isRandom();
  SaveAndRestore Depth(RandomDepth, RandomDepth + IsRandom);
  SmallVector<Register, 16> Before = Selector.Free, After = Before;
  // Whether a way with this rule that leaves so many registers is better than the best.
  auto IsBetter = [&](const Rule &R, const Cost &Sum, size_t Left) {
    if (!Answer.Best)
      return true;
    const Way &Best = *Answer.Best;
    if (SavesRegisters && Left != After.size())
      return Left > After.size();
    return orderOf(R, Sum) < orderOf(*Best.Outer, Best.Sum);
  };
  for (uint16_t Index : orderFor(Q)) {
    const Rule &R = Rules[Index];
    // The values can only add to the cost of the rule.
    auto CanWin = [&] {
      // After too many steps, any way will do.
      bool IsEnough = isOver() || IsRandom ||
                      (Answer.Best && isPreferred(*Answer.Best->Outer));
      return !Answer.Best ||
             (!IsEnough && IsBetter(R, trialCost(R), Before.size()));
    };
    if (!CanWin())
      break;
    // After too many steps, only instructions count. Without rewrites, each step goes to
    // a smaller expression, so the search ends soon.
    if ((isOver() && R.IsRewrite) || !Selector.canHold(R, Q.Result))
      continue;
    SmallVector<Match, 2> Tried;
    Selector.firstMatch(R, Q.Root, [&](Match &M) -> std::optional<bool> {
      SmallVector<Register, 8> Slots;
      if (R.IsRewrite) {
        if (any_of(Tried, [&](const Match &Other) {
              return Other.Constants == M.Constants &&
                     onlySwaps(R, Other.Values, M.Values);
            }))
          return std::nullopt;
        Tried.push_back(M);
      } else {
        if (!Selector.fitsRegisters(R, M, Q.Result, Slots))
          return std::nullopt;
      }
      if (!CanWin())
        return true;
      ++Steps;
      Selector.Free = Before;
      Found Next = R.IsRewrite ? follow(R, M, Q.Result)
                               : insertRule(R, M, Slots);
      if (!Next.Best) {
        Answer.Left.add(Next.Left);
      } else if (IsBetter(R, Next.Best->Sum, Selector.Free.size())) {
        Answer.Best = Next.Best;
        After = Selector.Free;
      }
      return std::nullopt;
    });
  }
  Selector.Free = After;
  return Answer;
}

/// The cheapest way that starts with the instructions of a rule.
RuleSelector::Search::Found
RuleSelector::Search::insertRule(const Rule &R, const Match &M,
                                 MutableArrayRef<Register> Slots) {
  Way W;
  W.Kind = Way::ByRule;
  W.Outer = &R;
  W.Swaps = M.Swaps;
  W.Sum = trialCost(R);
  LeftOut Left;
  auto Add = [&](Node N, Register Reg, bool IsKnown) {
    if (!IsKnown || !isThere(*N))
      return addPart(W, cheapest(N, Reg), Left);
    W.Parts.push_back(nullptr);
    return true;
  };
  if (!Selector.fillSlots(R, M, Slots, Add) ||
      !addCopies(R, SmallVector<Register, 8>(Slots.begin(), Slots.end()), W,
                 Left))
    return {nullptr, Left};
  return {make(std::move(W))};
}

/// The copies that RuleSelector::insert adds after register allocation, when the rule is
/// inserted and when it is expanded. They are real instructions, also between two new
/// registers: LLVM does not join registers any more. The way keeps those for `insert`. When a
/// rule is expanded, no register is free, so these copies cannot take one of another part.
bool RuleSelector::Search::addCopies(const Rule &R,
                                     SmallVector<Register, 8> Slots, Way &W,
                                     LeftOut &Left) {
  MachineFunction &MF = *Selector.MBB.getParent();
  if (MF.getRegInfo().isSSA())
    return true;
  auto Copy = [&](Register From, Register To, bool IsInserted) {
    Found Part = cheapest(Selector.copyOf(From), To);
    if (!Part.Best) {
      Left = Part.Left;
      return false;
    }
    if (IsInserted)
      W.Copies.push_back(Part.Best);
    return addCost(W.Sum, Part.Best->Sum);
  };
  const TargetSubtargetInfo &STI = MF.getSubtarget();
  if (R.PseudoOpcode) {
    const MCInstrDesc &Desc = STI.getInstrInfo()->get(R.PseudoOpcode);
    for (auto [Slot, Operand] : enumerate(R.PseudoOperands)) {
      int Tied = Desc.getOperandConstraint(Operand, MCOI::TIED_TO);
      if (Tied < 0)
        continue;
      Register To = Slots[find(R.PseudoOperands, Tied) - R.PseudoOperands.begin()];
      if (Slots[Slot] == To)
        continue;
      if (!Copy(Slots[Slot], To, /*IsInserted=*/true))
        return false;
      Slots[Slot] = To;
    }
  }
  // The same as in `expand`.
  bool IsPseudo = R.PseudoOpcode;
  SaveAndRestore Makes(Selector.MakesRegisters,
                       Selector.MakesRegisters && !IsPseudo);
  SaveAndRestore Expanded(Selector.IsExpanded, Selector.IsExpanded || IsPseudo);
  std::optional<LiveRegUnits> InUse;
  // Without a pseudo-instruction, what a copy takes is not free any more for what follows.
  SmallVector<Register, 16> Free;
  if (IsPseudo) {
    std::swap(Free, Selector.Free);
    InUse = LiveRegUnits(*STI.getRegisterInfo());
    std::swap(InUse, Selector.InUse);
  }
  bool Done = true;
  for (const RuleStep &Step : R.Steps) {
    for (const StepOperand &S : Step.Operands) {
      if (S.Kind != StepOperand::Register)
        continue;
      Register From = registerOf(S.Input, Slots), To = registerOf(S.Output, Slots);
      if (Done && From && To && From != To)
        Done = Copy(From, To, /*IsInserted=*/!IsPseudo);
    }
    if (IsPseudo)
      Selector.InUse.reset();
  }
  if (IsPseudo) {
    std::swap(InUse, Selector.InUse);
    std::swap(Free, Selector.Free);
  }
  return Done;
}

/// The cheapest way that starts with a rewrite. One with more rewrites inside each other
/// than the limit does not count, and neither does one whose result no rule can write.
RuleSelector::Search::Found
RuleSelector::Search::follow(const Rule &R, Match M, Register Result) {
  if (Rewrites >= MostRewrites) {
    HasTooManyRewrites = true;
    return leaveOut({/*IsLimited=*/true});
  }
  SaveAndRestore Depth(Rewrites, Rewrites + 1);
  Way W;
  W.Kind = Way::ByRule;
  W.Outer = &R;
  W.Swaps = M.Swaps;
  LeftOut Left;
  auto Add = [&](Node Value, Register Reg) {
    return addPart(W, cheapest(Value, Reg), Left);
  };
  if (!Selector.shareValues(R, M, Add) ||
      !addPart(W, cheapest(Selector.replacement(R, 0, M), Result), Left))
    return {nullptr, Left};
  return {make(std::move(W))};
}

const RuleSelector::Way *RuleSelector::Search::best(Node N, Register Result) {
  const Way *Best = search([&] { return cheapest(N, Result); }).Best;
  if (TrialCircles && trialTwice()) {
    TrialCircles = false;
    Search Old(Selector, SavesRegisters);
    trialCompare(Old, Old.best(N, Result), Best);
    TrialCircles = true;
  }
  return Best;
}

const RuleSelector::Way *RuleSelector::Search::bestBranch(Node Branch,
                                                          bool &IsOpposite) {
  Found Answer = search([&] { return branch(Branch, {}); });
  IsOpposite = Answer.IsOpposite;
  if (TrialCircles && trialTwice()) {
    TrialCircles = false;
    Search Old(Selector, SavesRegisters);
    bool Other = false;
    const Way *Before = Old.bestBranch(Branch, Other);
    trialCompare(Old, Before, Answer.Best, Other != IsOpposite);
    TrialCircles = true;
  }
  return Answer.Best;
}

void RuleSelector::Search::trialCompare(const Search &Old, const Way *Before, const Way *Now, bool Differs) {
  auto Text = [&](const Way *W) {
    std::string T;
    raw_string_ostream OS(T);
    if (W) {
      const Cost &C = W->Sum;
      OS << C.Cycles << ' ' << C.Overwritten << ' ' << C.Registers << ' ' << C.Bytes << ' ' << C.Flags;
      print(*W, OS);
    }
    return T;
  };
  TrialSame &T = trialSame();
  Differs |= Text(Before) != Text(Now) || (!Old.EndedEarly && Old.WasLimited != WasLimited);
  ++T.Searches; T.Limited += Old.EndedEarly; T.LimitedNow += EndedEarly; T.Other += Differs;
  T.Wrong += Differs && !Old.EndedEarly;
}

/// Forgets everything, for another search for the same expression.
void RuleSelector::Search::restart(unsigned NewMostRewrites) {
  Remembered.clear();
  HasCircles = false;
  Look = {};
  Steps = 0;
  IsTooDeep = false;
  MostRewrites = NewMostRewrites;
}

/// Runs a search without a trace in the selector.
///
/// Rewrites are tried first, because they cost nothing themselves. So at the limit of steps or
/// of depth, the best way so far can be very slow, also if there is a good one with few
/// rewrites. So this searches again with few of them inside each other, and takes the cheapest
/// way of all searches. Of two that cost the same, the first one wins.
RuleSelector::Search::Found
RuleSelector::Search::search(function_ref<Found()> Find) {
  assert(Steps == 0 && Ways.empty() && "each question needs a new search");
  SaveAndRestore Searching(Selector.IsSearching, true);
  const SmallVector<Register, 16> Before = Selector.Free;
  Found Answer = Find();
  size_t Left = Selector.Free.size();
  StringRef Function = Selector.MBB.getParent()->getName();
  if (FailsAtLimit && isOver())
    internalError("an expression needs too many steps", Function);
  EndedEarly = isOver();
  {
    uint64_t Bytes = 0;
    for (auto &[Parts, K] : Remembered)
      Bytes += sizeof(Parts) + sizeof(K) + 16 + 8 * Parts.capacity() + 4 * K.BackTo.capacity() + 4 * K.Free.capacity();
    for (auto &[Parts, Number] : Numbers)
      Bytes += sizeof(Parts) + 24 + 8 * Parts.capacity();
    trialSteps().add(Steps, Bytes + Ways.size() * sizeof(Way));
  }
  WasLimited = EndedEarly || HasTooManyRewrites;
  const unsigned FirstSteps = Steps;
  const bool WasTooDeep = IsTooDeep;
  // 0 if it is the first search.
  unsigned Few = 0;
  if (EndedEarly) {
    for (unsigned Most : {@FEW_REWRITES@}) {
      if (Most >= MaxRewrites)
        break;
      Selector.Free = Before;
      // Only the ways of the best search stay, because each can have many.
      std::deque<Way> Others;
      std::swap(Ways, Others);
      restart(Most);
      Found Next = Find();
      size_t NextLeft = Selector.Free.size();
      auto IsBetter = [&] {
        if (!Next.Best || !Answer.Best)
          return Next.Best != nullptr;
        if (SavesRegisters && NextLeft != Left)
          return NextLeft > Left;
        return orderOf(Next.Best->Sum) < orderOf(Answer.Best->Sum);
      };
      if (IsBetter()) {
        Answer = Next;
        Left = NextLeft;
        Few = Most;
      } else {
        std::swap(Ways, Others);
      }
    }
  }
  Selector.Free = Before;
  if (TestCosts) {
    if (WasTooDeep)
      errs() << "too deep ";
    errs() << "costs " << Function << " in " << FirstSteps << " steps";
    if (Few)
      errs() << " and with " << Few << " rewrites";
    errs() << ':';
    if (Answer.Best) {
      const Cost &C = Answer.Best->Sum;
      errs() << ' ' << C.Cycles << ' ' << C.Overwritten << ' ' << C.Registers
             << ' ' << C.Bytes << ' ' << C.Flags;
      print(*Answer.Best, errs());
    }
    errs() << '\n';
  }
  return Answer;
}

/// Lists the rules of a way in the order of their instructions.
void RuleSelector::Search::print(const Way &W, raw_ostream &OS) {
  if (W.Kind != Way::InRegister)
    for (const Way *Part : W.Parts)
      if (Part)
        print(*Part, OS);
  if (W.Kind == Way::ByRule && !W.Outer->IsRewrite)
    OS << ' ' << W.Outer->Name;
  if (W.Kind == Way::ByBranch)
    OS << " P_SELECT";
}

struct OldLeftOut {
  /// The outermost open operation that one of them came back to.
  size_t BackTo = SIZE_MAX;
  /// Whether one needed more rewrites inside each other than the limit.
  bool IsLimited = false;

  void add(const OldLeftOut &Other) {
    BackTo = std::min(BackTo, Other.BackTo);
    IsLimited |= Other.IsLimited;
  }
};

/// What the search depended on since it started for the innermost operation.
struct OldLooked {
  OldLeftOut Left;
  /// The most rewrites that were inside each other.
  unsigned Rewrites = 0;
};

class RuleSelector::OldSearch {
  RuleSelector &Selector;
  std::deque<Way> Ways;
  const Way Here;

  /// The best way, if there is one.
  struct Found {
    const Way *Best = nullptr;
    /// Why there may be none, see OldLeftOut.
    OldLeftOut Left = {};
    /// Whether nothing else is tried or compared, see apply.
    bool IsFinal = false;
    /// For a branch: whether this is one with the opposite condition.
    bool IsOpposite = false;
  };

  struct Question {
    Node Root;
    Register Result;
    Description Parts;
  };

  /// An answer that does not depend on what is around the operation.
  struct Known {
    const Way *Best;
    OldLeftOut Left;
    /// How many more rewrites were inside each other while looking for it.
    unsigned Rewrites;
    /// The steps that looked for it.
    unsigned Start, End;
    /// Which registers are still free.
    SmallVector<Register, 0> Free;
  };

  /// An operation for which rules are being compared.
  struct OpenOperation {
    const Description *Parts;
    /// The step in which this started.
    unsigned Since;
    /// See Seen.
    std::optional<unsigned> Seen;
  };

  /// The outermost one first.
  SmallVector<OpenOperation, 16> Open;
  OldLooked Look;
  using Answers = std::unordered_map<Description, Known, HashOfDescription>;
  Answers Remembered;
  /// See canWrite.
  std::unordered_map<Description, bool, HashOfDescription> ByRules;
  bool IsStrict = false;
  /// In which step a strict search looked at an operation for the first time.
  std::unordered_map<Description, unsigned, HashOfDescription> Seen;
  /// How many rewrites are being followed inside each other, and at most.
  unsigned Rewrites = 0;
  unsigned MostRewrites = MaxRewrites;
  /// How many random choices are inside one another.
  unsigned RandomDepth = 0;
  unsigned Steps = 0;
  /// How many operations the search is inside of, also outside of a strict search.
  unsigned Depth = 0;
  bool IsTooDeep = false;
  /// Whether a way did not count anywhere because it needs too many rewrites.
  bool HasTooManyRewrites = false;
  /// See isLimited.
  bool WasLimited = false;
  /// See hasEndedEarly.
  bool EndedEarly = false;
  /// Whether the way that takes the fewest free registers is the best.
  const bool SavesRegisters;

public:
  /// For one call of `best` or `bestBranch`: after a limit, answers that are left over can
  /// name ways that are gone, and the limit for rewrites is not the usual one any more.
  explicit OldSearch(RuleSelector &Selector, bool SavesRegisters = false)
      : Selector(Selector), SavesRegisters(SavesRegisters) {}

  /// The best way to write N, or null.
  const Way *best(Node N, Register Result);
  /// The same for a branch. If only one with the opposite condition can be written,
  /// IsOpposite says so.
  const Way *bestBranch(Node Branch, bool &IsOpposite);
  /// Whether there can be another way that it did not find because of a limit.
  bool isLimited() const { return WasLimited; }
  /// Whether the first search ended early, so that its way is only an estimate. isOver says
  /// this only about the last one.
  bool hasEndedEarly() const { return EndedEarly; }

private:
  /// Whether it has reached a limit. Then it takes the best way so far.
  bool isOver() const { return Steps > MaxSteps || IsTooDeep; }
  bool isRandom() const;
  SmallVector<uint16_t> orderFor(const Question &Q) const;
  Found search(function_ref<Found()> Find);
  void restart(unsigned NewMostRewrites);
  static void print(const Way &W, raw_ostream &OS);
  Question ask(Node Root, Register Result);
  void describe(Node N, Description &Parts, SmallVectorImpl<Node> &Operations,
                SmallVectorImpl<Register> &Registers,
                SmallVectorImpl<std::pair<size_t, Register>> &Calculated);
  Found leaveOut(OldLeftOut Left);
  const Way *make(Way W);
  Found cheapest(Node N, Register Result);
  std::optional<Found> recall(Question &Q);
  void open(const Description &Parts);
  Found compare(const Question &Q);
  Found orElse(Found First, ArrayRef<Register> Before,
               function_ref<Found(OldLeftOut)> Next);
  Found fallBack(const Question &Q, OldLeftOut Left);
  Found byBranch(Node Choice, OldLeftOut Left);
  Found branch(Node Branch, OldLeftOut Left);
  Found apply(const Question &Q, OldLeftOut Left);
  bool canWrite(const Question &Q);
  Found cheapestRule(const Question &Q);
  Found insertRule(const Rule &R, const Match &M, MutableArrayRef<Register> Slots);
  bool addCopies(const Rule &R, SmallVector<Register, 8> Slots, Way &W,
                 OldLeftOut &Left);
  Found follow(const Rule &R, Match M, Register Result);
  bool addPart(Way &W, const Found &Part, OldLeftOut &Left);
};

/// Returns false if the sum does not fit into 32 bits. Then the way does not count: a sum
/// that is too small could win.

const RuleSelector::Way *RuleSelector::OldSearch::make(Way W) {
  Ways.push_back(std::move(W));
  return &Ways.back();
}

/// Adds the next step of a way. Returns false if there is none, and Left then has the
/// reason, together with why this way was tried at all.
bool RuleSelector::OldSearch::addPart(Way &W, const Found &Part, OldLeftOut &Left) {
  if (!Part.Best) {
    Left.add(Part.Left);
    return false;
  }
  Left = {};
  W.Parts.push_back(Part.Best);
  return addCost(W.Sum, Part.Best->Sum);
}

RuleSelector::OldSearch::Found RuleSelector::OldSearch::leaveOut(OldLeftOut Left) {
  Look.Left.add(Left);
  return {nullptr, Left};
}

/// Adds a node with its operands. Operations gets those that are new, and Calculated those with
/// a register, with their place in Parts.
void RuleSelector::OldSearch::describe(
    Node N, Description &Parts, SmallVectorImpl<Node> &Operations,
    SmallVectorImpl<Register> &Registers,
    SmallVectorImpl<std::pair<size_t, Register>> &Calculated) {
  // The root is an operation, and is calculated in any case.
  bool IsRoot = Operations.empty();
  switch (N->Kind) {
  case SelectNode::Operation: {
    auto *Same =
        find_if(Operations, [&](Node Other) { return isSameNode(Other, N); });
    if (Same != Operations.end()) {
      bool IsAlike = isReadAlike(*Same, N);
      Parts.push_back(partOf(AgainPart, (Same - Operations.begin()) * 2 + IsAlike));
      if (IsAlike)
        return;
      // All other parts depend only on the register, and are there already.
    } else {
      Operations.push_back(N);
      if (N->Reg && !IsRoot) {
        if (N->IsShared)
          Parts.push_back(partOf(SharedPart));
        if (N->Op == RuleOp::Add && N->Children[1]->Kind == SelectNode::Constant)
          Parts.push_back(partOf(InProgramPart));
        Calculated.push_back({Parts.size(), N->Reg});
      }
    }
    Parts.push_back(partOf(OperationPart, unsigned(N->Op)));
    for (Node Child : N->Children)
      describe(Child, Parts, Operations, Registers, Calculated);
    return;
  }
  case SelectNode::Value:
    Parts.push_back(partOf(N->Reg, Registers));
    return;
  case SelectNode::Constant:
    if (N->IsShared)
      Parts.push_back(partOf(SharedPart));
    if (N->Reg)
      Calculated.push_back({Parts.size(), N->Reg});
    Parts.push_back(partOf(ConstantPart, N->Number));
    return;
  case SelectNode::Symbol:
    Parts.push_back(partOf(SymbolPart));
    return;
  case SelectNode::Label:
    Parts.push_back(partOf(LabelPart));
    return;
  }
}

RuleSelector::OldSearch::Question RuleSelector::OldSearch::ask(Node Root,
                                                         Register Result) {
  Question Q{Root, Result, {}};
  Q.Parts.reserve(16);
  // This changes later, see recall.
  Q.Parts.push_back(partOf(RewritesPart, -1));
  Q.Parts.push_back(partOf(ModePart, Selector.IsCopying |
                                         Selector.MakesRegisters << 1 |
                                         Selector.IsExpanded << 2 |
                                         Selector.InUse.has_value() << 3));
  for (Register Reg : Selector.Free)
    Q.Parts.push_back(partOf(FreePart, Reg.id()));
  SmallVector<Node, 8> Operations;
  SmallVector<Register, 8> Registers;
  SmallVector<std::pair<size_t, Register>, 8> Calculated;
  Q.Parts.push_back(Result ? partOf(Result, Registers) : partOf(NoResultPart));
  describe(Root, Q.Parts, Operations, Registers, Calculated);
  // What is calculated at one place can be a value at another one, before or after it, and a
  // rule can name both the same. The result can be in this register too.
  //
  // All other registers of operations and constants change nothing. A rule can name two
  // constants the same if they are equal. So they are left out, because a rewrite makes the
  // same ones without a register, and must be seen to lead back. But if registers can run out,
  // it matters whether there is one already.
  //
  // One case is still missing: two constants in one register do not fit an instruction whose
  // two inputs must be different registers. No rule has such an instruction.
  for (auto [Place, Reg] : Calculated) {
    if (Selector.MakesRegisters && !is_contained(Registers, Reg))
      continue;
    Q.Parts.push_back(partOf(WithRegisterPart, Place));
    Q.Parts.push_back(partOf(Reg, Registers));
  }
  return Q;
}

RuleSelector::OldSearch::Found RuleSelector::OldSearch::cheapest(Node N,
                                                           Register Result) {
  if (isThere(*N) && !Result.isPhysical()) {
    // LLVM joins two new registers, but not after register allocation.
    bool IsJoined = Selector.MBB.getParent()->getRegInfo().isSSA();
    if (!Result || N->Reg == Result || (N->Reg.isVirtual() && IsJoined))
      return {&Here};
    // Only a rule may copy the stack pointer.
    Found Copy = compare(
        ask(Selector.copyOf(N->Reg), Result));
    if (!Copy.Best)
      return Copy;
    Way Copied;
    Copied.Parts.push_back(Copy.Best);
    return {make(std::move(Copied))};
  }
  ++Steps;
  Question Q = ask(Selector.rootOf(N), Result);
  bool IsRandom = isRandom();
  if (!IsRandom)
    if (std::optional<Found> Answer = recall(Q))
      return *Answer;
  unsigned Start = Steps;
  OldLooked Outside = std::exchange(Look, OldLooked{{}, Rewrites});
  SaveAndRestore Deeper(Depth, Depth + 1);
  IsTooDeep |= Depth > MaxDepth;
  Found Answer = compare(Q);
  OldLooked Inside = std::exchange(Look, Outside);
  Look.Left.add(Inside.Left);
  Look.Rewrites = std::max(Look.Rewrites, Inside.Rewrites);
  // Otherwise, there can be a better way when the outer operation is not open.
  if (!IsRandom && Inside.Left.BackTo >= Open.size()) {
    if (Inside.Left.IsLimited)
      Q.Parts.front() = partOf(RewritesPart, Rewrites);
    // What came back only came back to the operation itself.
    Remembered[std::move(Q.Parts)] = {
        Answer.Best,
        {SIZE_MAX, Answer.Left.IsLimited},
        Inside.Rewrites - Rewrites,
        Start,
        Steps,
        SmallVector<Register, 0>(ArrayRef(Selector.Free))};
  }
  return Answer;
}

/// The best way from before, if it is the best one here too.
std::optional<RuleSelector::OldSearch::Found>
RuleSelector::OldSearch::recall(Question &Q) {
  for (bool IsLimited : {false, true}) {
    int64_t Before = Q.Parts.front();
    if (IsLimited)
      Q.Parts.front() = partOf(RewritesPart, Rewrites);
    auto Place = Remembered.find(Q.Parts);
    Q.Parts.front() = Before;
    if (Place == Remembered.end())
      continue;
    const Known &K = Place->second;
    unsigned Most = Rewrites + K.Rewrites;
    if (!IsLimited && Most > MostRewrites)
      continue;
    // If this way leads back to an open operation, it is only not cheaper than the rest of
    // it alone. But in a strict search, what leads back also decides which last resorts
    // there are. So no operation may be open that these steps looked at. If it was open
    // during all of them, they did not: such an answer is not remembered.
    if (IsStrict && any_of(Open, [&](const OpenOperation &Other) {
          return Other.Since >= K.Start && Other.Seen && *Other.Seen <= K.End;
        }))
      continue;
    Look.Left.IsLimited |= IsLimited;
    Look.Rewrites = std::max(Look.Rewrites, Most);
    Selector.Free.assign(K.Free.begin(), K.Free.end());
    return Found{K.Best, K.Left};
  }
  return std::nullopt;
}

void RuleSelector::OldSearch::open(const Description &Parts) {
  std::optional<unsigned> First;
  if (IsStrict)
    if (auto Place = Seen.find(Parts); Place != Seen.end())
      First = Place->second;
  Open.push_back({&Parts, Steps, First});
}

/// Looks for the best way to write an operation, first with rules.
RuleSelector::OldSearch::Found
RuleSelector::OldSearch::compare(const Question &Q) {
  if (IsStrict)
    Seen.try_emplace(Q.Parts, Steps);
  // Costs are never negative, so a way that comes back to an operation that is still
  // open is never cheaper than the rest of that way alone.
  auto *Same = find_if(
      Open, [&](const OpenOperation &Other) { return *Other.Parts == Q.Parts; });
  if (Same != Open.end())
    return leaveOut({size_t(Same - Open.begin())});
  open(Q.Parts);
  SmallVector<Register, 16> Before = Selector.Free;
  Found Answer = apply(Q, {});
  if (!Selector.IsCopying)
    Answer = orElse(Answer, Before,
                    [&](OldLeftOut Left) { return fallBack(Q, Left); });
  Answer.IsFinal = false;
  Open.pop_back();
  return Answer;
}

/// Tries the next last resort, with the registers that were free Before, unless the first
/// one is final. The first one stays if both are equal.
RuleSelector::OldSearch::Found
RuleSelector::OldSearch::orElse(Found First, ArrayRef<Register> Before,
                             function_ref<Found(OldLeftOut)> Next) {
  if (First.IsFinal)
    return First;
  SmallVector<Register, 16> After = std::exchange(
      Selector.Free, SmallVector<Register, 16>(Before.begin(), Before.end()));
  Found Second = Next(First.Left);
  if (!First.Best)
    return Second;
  auto IsBetter = [&] {
    if (SavesRegisters && Selector.Free.size() != After.size())
      return Selector.Free.size() > After.size();
    return orderOf(Second.Best->Sum) < orderOf(First.Best->Sum);
  };
  if (Second.Best && IsBetter())
    return Second;
  Selector.Free = After;
  return First;
}

/// What to do if no rule fits: these have no pattern, but are always right.
RuleSelector::OldSearch::Found
RuleSelector::OldSearch::fallBack(const Question &Q, OldLeftOut Left) {
  Node N = Q.Root;
  // A way with these parts, whose costs are added.
  auto By = [&](Way::KindTy Kind, ArrayRef<const Way *> Parts,
                bool IsFinal) -> Found {
    Way W;
    W.Kind = Kind;
    OldLeftOut None;
    for (const Way *Part : Parts)
      if (!addPart(W, {Part}, None))
        return {};
    return {make(std::move(W)), {}, IsFinal};
  };
  auto Failed = [&](Found Answer) {
    Answer.Left.add(Left);
    return Answer;
  };
  // Perhaps only a copy can write the result's register.
  auto ThroughRegister = [&](OldLeftOut Why) -> Found {
    Left = Why;
    if (!Q.Result.isPhysical())
      return {nullptr, Left};
    Register Value = Selector.newRegister();
    if (!Value)
      return {nullptr, Left};
    Found First = cheapest(N, Value);
    if (!First.Best)
      return Failed(First);
    Found Second = cheapest(Selector.value(Value), Q.Result);
    return Second.Best ? By(Way::ByCopy, {First.Best, Second.Best}, false)
                       : Second;
  };
  SmallVector<Register, 16> Before = Selector.Free;
  if (N->Op == RuleOp::Copy) {
    // An instruction that copies may not be able to name a register such as the
    // stack pointer, where one that adds can.
    Selector.IsCopying = true;
    Found Answer = apply(ask(Selector.addition(N), Q.Result), Left);
    Selector.IsCopying = false;
    if (Answer.Best)
      Answer = By(Way::ByAddition, Answer.Best, Answer.IsFinal);
    // The value can be in any register already, so another copy changes nothing.
    if (N->Children[0]->Reg.isVirtual())
      return Answer;
    return orElse(Answer, Before, ThroughRegister);
  }
  if (isComparison(N->Op)) {
    Register Opposite = Selector.newRegister();
    if (!Opposite)
      return {nullptr, Left};
    Before = Selector.Free;
    Found Answer = apply(ask(Selector.opposite(N), Opposite), Left);
    if (Answer.Best) {
      Found Negated = cheapest(Selector.negated(Opposite), Q.Result);
      if (Negated.Best) {
        Answer = By(Way::ByOpposite, {Answer.Best, Negated.Best}, Answer.IsFinal);
      } else {
        Negated.Left.add(Answer.Left);
        Negated.IsFinal = Answer.IsFinal;
        Answer = Negated;
      }
    }
    return orElse(Answer, Before, [&](OldLeftOut Why) {
      Left = Why;
      Found Choice = cheapest(Selector.choice(N), Q.Result);
      return Choice.Best ? By(Way::BySelect, Choice.Best, false) : Failed(Choice);
    });
  }
  if (N->Op == RuleOp::Select) {
    Found Answer = apply(ask(Selector.oppositeChoice(N), Q.Result), Left);
    if (Answer.Best)
      Answer = By(Way::ByOppositeSelect, Answer.Best, Answer.IsFinal);
    return orElse(Answer, Before,
                  [&](OldLeftOut Why) { return byBranch(N, Why); });
  }
  return ThroughRegister(Left);
}

/// The values that the branch needs, the branch and a copy. After register allocation, this
/// is no way: LLVM cannot insert a branch any more.
RuleSelector::OldSearch::Found RuleSelector::OldSearch::byBranch(Node Choice,
                                                           OldLeftOut Left) {
  if (!Selector.MBB.getParent()->getRegInfo().isSSA())
    return {nullptr, Left};
  Node Condition = Choice->Children[0];
  Way W;
  W.Kind = Way::ByBranch;
  SmallVector<Node, 2> Compared;
  for (auto [Index, N] : enumerate(partsOfChoice(Choice))) {
    bool IsCompared = Index >= 2;
    Node There = N;
    if (N->Kind != SelectNode::Value &&
        !(IsCompared && N->Kind == SelectNode::Constant)) {
      Register Reg = N->Reg ? N->Reg : Selector.newRegister();
      if (!Reg)
        return {nullptr, Left};
      if (!addPart(W, cheapest(N, Reg), Left))
        return {nullptr, Left};
      There = Selector.value(Reg);
    } else {
      W.Parts.push_back(nullptr);
    }
    if (IsCompared)
      Compared.push_back(There);
  }
  // LLVM inserts these later.
  SelectNode Label;
  Label.Kind = SelectNode::Label;
  Found Branch = branch(
      Selector.operation(RuleOp::Branch,
                         {Selector.operation(Condition->Op, Compared),
                          Selector.add(std::move(Label))}),
      Left);
  if (!Branch.Best)
    return Branch;
  Node Copy =
      Selector.copyOf(Selector.newVirtual());
  Found Copied = cheapest(Copy, Selector.newVirtual());
  if (!Copied.Best)
    return Copied;
  if (!addCost(W.Sum, Branch.Best->Sum) || !addCost(W.Sum, Copied.Best->Sum))
    return {};
  return {make(std::move(W))};
}

RuleSelector::OldSearch::Found
RuleSelector::OldSearch::branch(Node Branch, OldLeftOut Left) {
  SmallVector<Register, 16> Before = Selector.Free;
  Found First = apply(ask(Branch, Register()), Left);
  Found Answer = orElse(First, Before, [&](OldLeftOut Why) {
    Node Opposite = Selector.operation(
        RuleOp::Branch,
        {Selector.opposite(Branch->Children[0]), Branch->Children[1]});
    return apply(ask(Opposite, Register()), Why);
  });
  Answer.IsOpposite = Answer.Best != First.Best;
  return Answer;
}

/// The cheapest way with a rule for this very operation. If there is none, the caller
/// tries something else, such as the opposite condition or a branch.
///
/// Such a last resort never wins against a rule. But a rule can have no way only because
/// it leads back to something that is open. Then the operation has no way here at all:
/// the last resort could be cheaper, and the cost would depend on where the search
/// started. So canWrite decides, for which nothing is around the operation.
///
/// If rules cannot write it, they can still lead to another operation that has a last
/// resort. The best of these ways is not final, and the caller compares it with the last
/// resorts of this operation. So one more rewrite can never take away the only way, or make
/// it dearer.
RuleSelector::OldSearch::Found
RuleSelector::OldSearch::apply(const Question &Q, OldLeftOut Left) {
  RuleOp Op = Q.Root->Op;
  bool HasLastResort = Q.Result.isPhysical() || Op == RuleOp::Branch ||
                       Op == RuleOp::Copy || Op == RuleOp::Select ||
                       isComparison(Op);
  bool CanWrite = !HasLastResort || IsStrict || canWrite(Q);
  Found Answer = cheapestRule(Q);
  Answer.Left.add(Left);
  if (Answer.Best) {
    // After too many steps, any way will do.
    Answer.IsFinal =
        CanWrite || isOver() || isPreferred(*Answer.Best->Outer);
  } else if (HasLastResort && !isOver()) {
    // The innermost open operation is this one, or the one that this is a last resort
    // of. There is none around a branch of the program.
    size_t Itself = Open.empty() ? 0 : Open.size() - 1;
    Answer.IsFinal = !IsStrict ? CanWrite
                               : Answer.Left.BackTo < Itself ||
                                     (Answer.Left.IsLimited && Rewrites > 0);
  }
  return Answer;
}

/// Whether rules can write an operation if nothing is around it, except the operation
/// that it is a last resort of.
///
/// The operations inside may need a last resort too. While this looks for an answer, one
/// is only taken if it depends on nothing that is open. Otherwise, two operations that
/// only lead to each other would each have a way if the other one has none. So neither
/// has one, and each takes the cheapest last resort of both, see apply.
///
/// Nothing that was found before may be used, because the answer would then depend on
/// what was asked before.
bool RuleSelector::OldSearch::canWrite(const Question &Q) {
  const Description *Around = Open.empty() ? nullptr : Open.back().Parts;
  if (Around && *Around == Q.Parts)
    Around = nullptr;
  Description Asked = Q.Parts;
  if (Around)
    append_range(Asked, *Around);
  auto Place = ByRules.find(Asked);
  if (Place != ByRules.end())
    return Place->second;

  SaveAndRestore Strict(IsStrict, true);
  SaveAndRestore NoRewrites(Rewrites, 0u);
  SaveAndRestore Before(Selector.Free);
  OldLooked Outside = std::exchange(Look, {});
  Answers Others = std::exchange(Remembered, {});
  auto Outer = std::exchange(Open, {});
  if (Around)
    open(*Around);
  bool CanWrite = cheapestRule(Q).Best;
  Open = std::move(Outer);
  Remembered = std::move(Others);
  Seen.clear();
  Look = Outside;
  ByRules.emplace(std::move(Asked), CanWrite);
  return CanWrite;
}

/// Whether a hidden option for tests makes the choice of the next rule random.
///
/// If only some registers are free, the cost decides. A random rule could take those that
/// the rest of the expression needs. A price is always that of the cheapest way.
bool RuleSelector::OldSearch::isRandom() const {
  return Seed.getNumOccurrences() && RandomDepth < MaxRandomDepth && !IsStrict &&
         !Selector.Notes &&
         (Selector.MakesRegisters || Selector.Free.empty());
}

/// The rules for an operation, in the order in which to try them. The table has them by
/// their own cost. So if the values cost nothing, the first one is the best.
///
/// A random order depends only on the seed, the function, and what to select.
SmallVector<uint16_t>
RuleSelector::OldSearch::orderFor(const Question &Q) const {
  SmallVector<uint16_t> Order(RulesByOperation[unsigned(Q.Root->Op)]);
  if (isRandom())
    RandomOrder(Selector.MBB, *Q.Root, Q.Result).sort(Order);
  if (!PreferredRule.empty())
    std::stable_partition(Order.begin(), Order.end(), [](uint16_t Index) {
      return isPreferred(Rules[Index]);
    });
  return Order;
}

/// The cheapest way that starts with a rule for this very operation, or none.
RuleSelector::OldSearch::Found
RuleSelector::OldSearch::cheapestRule(const Question &Q) {
  // What `compare` looks at is open already. What it falls back to is not.
  bool IsNew = Open.empty() || *Open.back().Parts != Q.Parts;
  if (IsNew)
    open(Q.Parts);
  Found Answer;
  bool IsRandom = isRandom();
  SaveAndRestore Depth(RandomDepth, RandomDepth + IsRandom);
  SmallVector<Register, 16> Before = Selector.Free, After = Before;
  // Whether a way with this rule that leaves so many registers is better than the best.
  auto IsBetter = [&](const Rule &R, const Cost &Sum, size_t Left) {
    if (!Answer.Best)
      return true;
    const Way &Best = *Answer.Best;
    if (SavesRegisters && Left != After.size())
      return Left > After.size();
    return orderOf(R, Sum) < orderOf(*Best.Outer, Best.Sum);
  };
  for (uint16_t Index : orderFor(Q)) {
    const Rule &R = Rules[Index];
    // The values can only add to the cost of the rule.
    auto CanWin = [&] {
      // Any way answers canWrite. After too many steps, it does here too.
      bool IsEnough = IsStrict || isOver() || IsRandom ||
                      (Answer.Best && isPreferred(*Answer.Best->Outer));
      return !Answer.Best ||
             (!IsEnough && IsBetter(R, costOf(R), Before.size()));
    };
    if (!CanWin())
      break;
    // After too many steps, only instructions count. Without rewrites, each step goes to
    // a smaller expression, so the search ends soon.
    if ((isOver() && R.IsRewrite) || !Selector.canHold(R, Q.Result))
      continue;
    SmallVector<Match, 2> Tried;
    Selector.firstMatch(R, Q.Root, [&](Match &M) -> std::optional<bool> {
      SmallVector<Register, 8> Slots;
      if (R.IsRewrite) {
        if (any_of(Tried, [&](const Match &Other) {
              return Other.Constants == M.Constants &&
                     onlySwaps(R, Other.Values, M.Values);
            }))
          return std::nullopt;
        Tried.push_back(M);
      } else {
        if (!Selector.fitsRegisters(R, M, Q.Result, Slots))
          return std::nullopt;
      }
      if (!CanWin())
        return true;
      ++Steps;
      Selector.Free = Before;
      Found Next = R.IsRewrite ? follow(R, M, Q.Result)
                               : insertRule(R, M, Slots);
      if (!Next.Best) {
        Answer.Left.add(Next.Left);
      } else if (IsBetter(R, Next.Best->Sum, Selector.Free.size())) {
        Answer.Best = Next.Best;
        After = Selector.Free;
      }
      return std::nullopt;
    });
  }
  Selector.Free = After;
  if (IsNew)
    Open.pop_back();
  return Answer;
}

/// The cheapest way that starts with the instructions of a rule.
RuleSelector::OldSearch::Found
RuleSelector::OldSearch::insertRule(const Rule &R, const Match &M,
                                 MutableArrayRef<Register> Slots) {
  Way W;
  W.Kind = Way::ByRule;
  W.Outer = &R;
  W.Swaps = M.Swaps;
  W.Sum = costOf(R);
  OldLeftOut Left;
  auto Add = [&](Node N, Register Reg, bool IsKnown) {
    if (!IsKnown || !isThere(*N))
      return addPart(W, cheapest(N, Reg), Left);
    W.Parts.push_back(nullptr);
    return true;
  };
  if (!Selector.fillSlots(R, M, Slots, Add) ||
      !addCopies(R, SmallVector<Register, 8>(Slots.begin(), Slots.end()), W,
                 Left))
    return {nullptr, Left};
  return {make(std::move(W))};
}

/// The copies that RuleSelector::insert adds after register allocation, when the rule is
/// inserted and when it is expanded. They are real instructions, also between two new
/// registers: LLVM does not join registers any more. The way keeps those for `insert`. When a
/// rule is expanded, no register is free, so these copies cannot take one of another part.
bool RuleSelector::OldSearch::addCopies(const Rule &R,
                                     SmallVector<Register, 8> Slots, Way &W,
                                     OldLeftOut &Left) {
  MachineFunction &MF = *Selector.MBB.getParent();
  if (MF.getRegInfo().isSSA())
    return true;
  auto Copy = [&](Register From, Register To, bool IsInserted) {
    Found Part = cheapest(Selector.copyOf(From), To);
    if (!Part.Best) {
      Left = Part.Left;
      return false;
    }
    if (IsInserted)
      W.Copies.push_back(Part.Best);
    return addCost(W.Sum, Part.Best->Sum);
  };
  const TargetSubtargetInfo &STI = MF.getSubtarget();
  if (R.PseudoOpcode) {
    const MCInstrDesc &Desc = STI.getInstrInfo()->get(R.PseudoOpcode);
    for (auto [Slot, Operand] : enumerate(R.PseudoOperands)) {
      int Tied = Desc.getOperandConstraint(Operand, MCOI::TIED_TO);
      if (Tied < 0)
        continue;
      Register To = Slots[find(R.PseudoOperands, Tied) - R.PseudoOperands.begin()];
      if (Slots[Slot] == To)
        continue;
      if (!Copy(Slots[Slot], To, /*IsInserted=*/true))
        return false;
      Slots[Slot] = To;
    }
  }
  // The same as in `expand`.
  bool IsPseudo = R.PseudoOpcode;
  SaveAndRestore Makes(Selector.MakesRegisters,
                       Selector.MakesRegisters && !IsPseudo);
  SaveAndRestore Expanded(Selector.IsExpanded, Selector.IsExpanded || IsPseudo);
  std::optional<LiveRegUnits> InUse;
  // Without a pseudo-instruction, what a copy takes is not free any more for what follows.
  SmallVector<Register, 16> Free;
  if (IsPseudo) {
    std::swap(Free, Selector.Free);
    InUse = LiveRegUnits(*STI.getRegisterInfo());
    std::swap(InUse, Selector.InUse);
  }
  bool Done = true;
  for (const RuleStep &Step : R.Steps) {
    for (const StepOperand &S : Step.Operands) {
      if (S.Kind != StepOperand::Register)
        continue;
      Register From = registerOf(S.Input, Slots), To = registerOf(S.Output, Slots);
      if (Done && From && To && From != To)
        Done = Copy(From, To, /*IsInserted=*/!IsPseudo);
    }
    if (IsPseudo)
      Selector.InUse.reset();
  }
  if (IsPseudo) {
    std::swap(InUse, Selector.InUse);
    std::swap(Free, Selector.Free);
  }
  return Done;
}

/// The cheapest way that starts with a rewrite. One with more rewrites inside each other
/// than the limit does not count, and neither does one whose result no rule can write.
RuleSelector::OldSearch::Found
RuleSelector::OldSearch::follow(const Rule &R, Match M, Register Result) {
  if (Rewrites >= MostRewrites) {
    HasTooManyRewrites = true;
    return leaveOut({SIZE_MAX, true});
  }
  SaveAndRestore Depth(Rewrites, Rewrites + 1);
  Way W;
  W.Kind = Way::ByRule;
  W.Outer = &R;
  W.Swaps = M.Swaps;
  OldLeftOut Left;
  auto Add = [&](Node Value, Register Reg) {
    return addPart(W, cheapest(Value, Reg), Left);
  };
  if (!Selector.shareValues(R, M, Add) ||
      !addPart(W, cheapest(Selector.replacement(R, 0, M), Result), Left))
    return {nullptr, Left};
  return {make(std::move(W))};
}

const RuleSelector::Way *RuleSelector::OldSearch::best(Node N, Register Result) {
  return search([&] { return cheapest(N, Result); }).Best;
}

const RuleSelector::Way *RuleSelector::OldSearch::bestBranch(Node Branch,
                                                          bool &IsOpposite) {
  Found Answer = search([&] { return branch(Branch, {}); });
  IsOpposite = Answer.IsOpposite;
  return Answer.Best;
}

/// Forgets everything, for another search for the same expression.
void RuleSelector::OldSearch::restart(unsigned NewMostRewrites) {
  Remembered.clear();
  ByRules.clear();
  Look = {};
  Steps = 0;
  IsTooDeep = false;
  MostRewrites = NewMostRewrites;
}

/// Runs a search without a trace in the selector.
///
/// Rewrites are tried first, because they cost nothing themselves. So at the limit of steps or
/// of depth, the best way so far can be very slow, also if there is a good one with few
/// rewrites. So this searches again with few of them inside each other, and takes the cheapest
/// way of all searches. Of two that cost the same, the first one wins.
RuleSelector::OldSearch::Found
RuleSelector::OldSearch::search(function_ref<Found()> Find) {
  assert(Steps == 0 && Ways.empty() && "each question needs a new search");
  SaveAndRestore Searching(Selector.IsSearching, true);
  const SmallVector<Register, 16> Before = Selector.Free;
  Found Answer = Find();
  size_t Left = Selector.Free.size();
  StringRef Function = Selector.MBB.getParent()->getName();
  if (FailsAtLimit && isOver())
    internalError("an expression needs too many steps", Function);
  EndedEarly = isOver();
  trialSteps(true).add(Steps, 0);
  WasLimited = EndedEarly || HasTooManyRewrites;
  const unsigned FirstSteps = Steps;
  const bool WasTooDeep = IsTooDeep;
  // 0 if it is the first search.
  unsigned Few = 0;
  if (EndedEarly) {
    for (unsigned Most : {@FEW_REWRITES@}) {
      if (Most >= MaxRewrites)
        break;
      Selector.Free = Before;
      // Only the ways of the best search stay, because each can have many.
      std::deque<Way> Others;
      std::swap(Ways, Others);
      restart(Most);
      Found Next = Find();
      size_t NextLeft = Selector.Free.size();
      auto IsBetter = [&] {
        if (!Next.Best || !Answer.Best)
          return Next.Best != nullptr;
        if (SavesRegisters && NextLeft != Left)
          return NextLeft > Left;
        return orderOf(Next.Best->Sum) < orderOf(Answer.Best->Sum);
      };
      if (IsBetter()) {
        Answer = Next;
        Left = NextLeft;
        Few = Most;
      } else {
        std::swap(Ways, Others);
      }
    }
  }
  Selector.Free = Before;
  if (TestCosts) {
    if (WasTooDeep)
      errs() << "too deep ";
    errs() << "costs " << Function << " in " << FirstSteps << " steps";
    if (Few)
      errs() << " and with " << Few << " rewrites";
    errs() << ':';
    if (Answer.Best) {
      const Cost &C = Answer.Best->Sum;
      errs() << ' ' << C.Cycles << ' ' << C.Overwritten << ' ' << C.Registers
             << ' ' << C.Bytes << ' ' << C.Flags;
      print(*Answer.Best, errs());
    }
    errs() << '\n';
  }
  return Answer;
}

/// Lists the rules of a way in the order of their instructions.
void RuleSelector::OldSearch::print(const Way &W, raw_ostream &OS) {
  if (W.Kind != Way::InRegister)
    for (const Way *Part : W.Parts)
      if (Part)
        print(*Part, OS);
  if (W.Kind == Way::ByRule && !W.Outer->IsRewrite)
    OS << ' ' << W.Outer->Name;
  if (W.Kind == Way::ByBranch)
    OS << " P_SELECT";
}

/// For the trial: the search that the option names.
class RuleSelector::AnySearch {
  std::optional<Search> New;
  std::optional<OldSearch> Old;

public:
  explicit AnySearch(RuleSelector &Selector, bool SavesRegisters = false) {
    if (TrialLastResort == "old")
      Old.emplace(Selector, SavesRegisters);
    else
      New.emplace(Selector, SavesRegisters);
  }
  const Way *best(Node N, Register Result) {
    return Old ? Old->best(N, Result) : New->best(N, Result);
  }
  const Way *bestBranch(Node Branch, bool &IsOpposite) {
    return Old ? Old->bestBranch(Branch, IsOpposite) : New->bestBranch(Branch, IsOpposite);
  }
  bool isLimited() const { return Old ? Old->isLimited() : New->isLimited(); }
  bool hasEndedEarly() const { return Old ? Old->hasEndedEarly() : New->hasEndedEarly(); }
};

/// Whether the result of the rule can be there now. This does not look at its pattern.
bool RuleSelector::canHold(const Rule &R, Register Result) const {
  // Nothing would expand a pseudo-instruction any more.
  if (IsExpanded && (R.PseudoOpcode || !keepsOthers(R)))
    return false;
  if (R.Into ? Result != Register(R.Into)
             : R.ResultSlot != NoSlot && !allows(R, R.ResultSlot, Result))
    return false;
  return Result != Register(StackPointer) || R.MovesSP;
}

/// Whether the rule is right with the registers that are known already, and enough
/// others are left. Slots gets those that are known. Other values are copied or
/// calculated.
bool RuleSelector::fitsRegisters(const Rule &R, const Match &M, Register Result,
                                 SmallVectorImpl<Register> &Slots) const {
  Slots.assign(R.NumSlots, Register());
  for (auto [Slot, Value] : enumerate(M.Values))
    if (Value->Reg && allows(R, Slot, Value->Reg))
      Slots[Slot] = Value->Reg;
  bool HasNoRegister = !MakesRegisters && Free.empty();
  if ((IsCopying || HasNoRegister) &&
      is_contained(ArrayRef(Slots).take_front(M.Values.size()), Register()))
    return false;
  if (R.ResultSlot != NoSlot)
    setSlot(R, R.ResultSlot, Result, Slots);
  return keepsApart(R, Slots) &&
         !(HasNoRegister && is_contained(Slots, Register()));
}

/// Tries N, and then its outermost operation alone if only a limit was in the way. A
/// larger expression reaches a limit earlier than its operations, and the work list only
/// says that each operation can be written with its operands in registers.
bool RuleSelector::orAlone(Node N,
                           function_ref<bool(Node, bool &IsLimited)> Try) {
  bool IsLimited = false;
  if (Try(N, IsLimited))
    return true;
  if (!IsLimited || !MakesRegisters)
    return false;
  N = alone(N);
  return N && Try(N, IsLimited);
}

/// The same operation with its operands in registers, as in the work list. LLVM selects
/// those of the program on their own later. This selects the others now, each perhaps
/// alone again. Returns null if that fails.
RuleSelector::Node RuleSelector::alone(Node N) {
  if (N->Kind != SelectNode::Operation)
    return nullptr;
  SmallVector<Node, 3> Operands;
  for (Node Operand : N->Children) {
    if (N->Op == RuleOp::Select && Operands.empty()) {
      // The comparison is a part of the choice.
      Operand = alone(Operand);
    } else if (Operand->Kind != SelectNode::Value && !isTarget(*Operand)) {
      Register Reg = Operand->Reg;
      if (!Reg && !select(Operand, Reg = newRegister()))
        return nullptr;
      Operand = value(Reg);
    }
    if (!Operand)
      return nullptr;
    Operands.push_back(Operand);
  }
  return operation(N->Op, Operands, N->Memory, N->Reg, N->IsShared);
}

bool RuleSelector::branch(Node Condition, MachineBasicBlock &True,
                          MachineBasicBlock &False) {
  return orAlone(Condition, [&](Node N, bool &IsLimited) {
    return tryBranch(N, True, False, IsLimited);
  });
}

bool RuleSelector::tryBranch(Node Condition, MachineBasicBlock &True,
                             MachineBasicBlock &False, bool &IsLimited) {
  auto Branch = [&](Node Condition, MachineBasicBlock &Target) {
    Node Label = target(MachineOperand::CreateMBB(&Target));
    return operation(RuleOp::Branch, {Condition, Label});
  };
  MachineBasicBlock *Target = &True, *Rest = &False;
  AnySearch Search(*this);
  bool IsOpposite;
  const Way *W = Search.bestBranch(Branch(Condition, True), IsOpposite);
  IsLimited |= Search.isLimited();
  if (!W)
    return false;
  if (IsOpposite) {
    Condition = opposite(Condition);
    std::swap(Target, Rest);
  }
  write(*W, Branch(Condition, *Target), Register());
  if (!MBB.isLayoutSuccessor(Rest))
    BuildMI(MBB, Position, DL,
            MBB.getParent()->getSubtarget().getInstrInfo()->get(JUMP))
        .addMBB(Rest);
  return true;
}

bool RuleSelector::select(Node N, Register Result) {
  return orAlone(N, [&](Node N, bool &IsLimited) {
    return trySelect(N, Result, IsLimited);
  });
}

bool RuleSelector::trySelect(Node N, Register Result, bool &IsLimited) {
  // With only some free registers, the cheapest way may take more than there are, and
  // another one less. So the second search prefers those that take few.
  for (bool SavesRegisters : {false, true}) {
    if (SavesRegisters && (MakesRegisters || Free.empty()))
      break;
    AnySearch Search(*this, SavesRegisters);
    if (const Way *W = Search.best(N, Result)) {
      write(*W, N, Result);
      return true;
    }
    IsLimited |= Search.isLimited();
  }
  return false;
}

bool RuleSelector::withoutRegisters(function_ref<bool()> Do) {
  SaveAndRestore NoVirtual(MakesRegisters, false);
  SmallVector<Register, 16> Kept;
  std::swap(Free, Kept);
  bool Done = Do();
  std::swap(Free, Kept);
  return Done;
}

bool RuleSelector::fits(Node N, Register Result) {
  return withoutRegisters([&] { return AnySearch(*this).best(N, Result); });
}

bool RuleSelector::selectWithFew(Node N, Register Result) {
  // Also if a cheaper way takes one: that can cost a place in the stack frame.
  return withoutRegisters([&] { return select(N, Result); }) ||
         select(N, Result);
}

std::optional<Cost> RuleSelector::price(Node N, Register Result,
                                        SmallVectorImpl<Register> &Read) {
  Noted Registers;
  SaveAndRestore Noting(Notes, &Registers);
  SaveAndRestore Searching(IsSearching, true);
  const Register FirstOwn = plannedRegister();
  AnySearch Search(*this);
  bool IsOpposite = false;
  const Way *W = N->Op == RuleOp::Branch ? Search.bestBranch(N, IsOpposite)
                                         : Search.best(N, Result);
  if (!W || Search.hasEndedEarly())
    return std::nullopt;
  if (IsOpposite)
    N = operation(RuleOp::Branch,
                  {opposite(N->Children[0]), N->Children[1]});
  write(*W, N, Result);
  // These instructions calculate the registers that only the search planned.
  copy_if(Registers.Read, std::back_inserter(Read), [&](Register Reg) {
    return Reg.isVirtual() && Reg.id() < FirstOwn.id() &&
           !is_contained(Registers.Calculated, Reg);
  });
  return W->Sum;
}

/// Whether an instruction loads a word near the code.
static bool stepLoadsWord(const RuleStep &Step) {
  return any_of(Step.Operands, [](const StepOperand &S) {
    return S.Kind == StepOperand::PoolNumber ||
           S.Kind == StepOperand::PoolSymbol;
  });
}

bool RuleSelector::loadsWord(const Way &W) {
  auto Loads = [](const Way *Part) { return Part && loadsWord(*Part); };
  return (W.Kind == Way::ByRule && any_of(W.Outer->Steps, stepLoadsWord)) ||
         any_of(W.Parts, Loads) || any_of(W.Copies, Loads);
}

bool RuleSelector::isLoaded(Node N) {
  // As for a price, the choice is never random.
  Noted Ignored;
  SaveAndRestore Noting(Notes, &Ignored);
  AnySearch Search(*this);
  const Way *W = Search.best(N, plannedRegister());
  return W && loadsWord(*W);
}

/// Inserts the instructions of a way, or only notes what they read. This names the same
/// nodes and takes the registers in the same order as the search, so the same ones are
/// free for each part.
void RuleSelector::write(const Way &W, Node N, Register Result) {
  if (W.BeatRule && !Notes && TrialCount)
    errs() << "VBTRIAL " << unsigned(W.Kind) << "\n";
  if (W.Kind == Way::InRegister) {
    if (!W.Parts.empty())
      return write(*W.Parts[0], copyOf(N->Reg), Result);
    if (Notes) {
      Notes->Read.push_back(N->Reg);
      return;
    }
    if (N->Reg == Result)
      return;
    MachineFunction &MF = *MBB.getParent();
    MachineInstr *Copy =
        BuildMI(MBB, Position, DL,
                MF.getSubtarget().getInstrInfo()->get(TargetOpcode::COPY), Result)
            .addReg(N->Reg);
    From.mark(*Copy, "");
    for (Register Reg : {N->Reg, Result})
      RegisterBankInfo::constrainGenericRegister(Reg, GPRRegClass,
                                                 MF.getRegInfo());
    return;
  }
  N = rootOf(N);
  SaveAndRestore Outer(From);
  if (N->Op == RuleOp::Copy)
    From.add(Purpose::Copy);
  switch (W.Kind) {
  case Way::InRegister:
    llvm_unreachable("handled above");
  case Way::ByRule:
    return writeRule(W, N, Result);
  case Way::ByAddition:
    return write(*W.Parts[0], addition(N), Result);
  case Way::ByOpposite: {
    Register Opposite = newRegister();
    write(*W.Parts[0], opposite(N), Opposite);
    return write(*W.Parts[1], negated(Opposite), Result);
  }
  case Way::BySelect:
    return write(*W.Parts[0], choice(N), Result);
  case Way::ByOppositeSelect:
    return write(*W.Parts[0], oppositeChoice(N), Result);
  case Way::ByBranch:
    return writeByBranch(W, N, Result);
  case Way::ByCopy: {
    Register Value = newRegister();
    write(*W.Parts[0], N, Value);
    return write(*W.Parts[1], value(Value), Result);
  }
  }
}

void RuleSelector::writeRule(const Way &W, Node N, Register Result) {
  const Rule &R = *W.Outer;
  Match M(R);
  M.Swaps = W.Swaps;
  bool Fits = match(R, 0, N, M);
  auto *Part = W.Parts.begin();
  if (R.IsRewrite) {
    Fits = Fits && shareValues(R, M, [&](Node Value, Register Reg) {
             // One with a register is selected on its own. Its cost is in this one.
             if (!Value->Reg || Notes)
               write(**Part, Value, Reg);
             if (Notes && !isThere(*Value))
               Notes->Calculated.push_back(Reg);
             ++Part;
             return true;
           });
    if (Fits)
      write(**Part, replacement(R, 0, M), Result);
  } else {
    SmallVector<Register, 8> Slots;
    Fits = Fits && fitsRegisters(R, M, Result, Slots) &&
           fillSlots(R, M, Slots, [&](Node Value, Register Reg, bool IsKnown) {
             if (!IsKnown || (Notes && *Part))
               write(**Part, Value, Reg);
             else if (Notes)
               Notes->Read.push_back(Reg);
             ++Part;
             return true;
           });
    if (Fits && !Notes) {
      SaveAndRestore Planned(Copies, ArrayRef(W.Copies));
      emit(R, M, Slots);
    }
  }
  if (!Fits)
    internalError(Twine("the rule ") + R.Name + " does not fit any more",
                  MBB.getParent()->getName());
  if (!Notes)
    noteUse(R);
}

/// Leaves a select to @ID@TargetLowering, which can create blocks.
void RuleSelector::writeByBranch(const Way &W, Node N, Register Result) {
  SmallVector<MachineOperand, 5> Operands = {
      MachineOperand::CreateImm(unsigned(N->Children[0]->Op))};
  for (auto [Value, Part] : zip_equal(partsOfChoice(N), W.Parts)) {
    if (Operands.size() > 2 && Value->Kind == SelectNode::Constant) {
      Operands.push_back(MachineOperand::CreateImm(Value->Number));
      continue;
    }
    Register Reg = Value->Reg ? Value->Reg : newRegister();
    if (!Value->Reg || (Notes && Part))
      write(*Part, Value, Reg);
    else if (Notes)
      Notes->Read.push_back(Reg);
    Operands.push_back(MachineOperand::CreateReg(Reg, /*isDef=*/false));
  }
  if (Notes)
    return;
  const TargetSubtargetInfo &STI = MBB.getParent()->getSubtarget();
  MachineInstr *Select =
      BuildMI(MBB, Position, DL, STI.getInstrInfo()->get(P_SELECT), Result)
          .add(Operands);
  From.mark(*Select, "");
  MachineRegisterInfo &MRI = MBB.getParent()->getRegInfo();
  for (const MachineOperand &Operand : Operands)
    if (Operand.isReg())
      RegisterBankInfo::constrainGenericRegister(Operand.getReg(), GPRRegClass,
                                                 MRI);
  RegisterBankInfo::constrainGenericRegister(Result, GPRRegClass, MRI);
}

Register RuleSelector::newRegister() {
  if (MakesRegisters) {
    MachineFunction &MF = *MBB.getParent();
    if (MF.getProperties().hasNoVRegs())
      internalError("a rule needs another register after register allocation",
                    MF.getName());
    return newVirtual();
  }
  if (Free.empty())
    return Register();
  Register Reg = Free.front();
  Free.erase(Free.begin());
  return Reg;
}

Register RuleSelector::plannedRegister() {
  return Register::index2VirtReg((1u << 30) + NumPlanned++);
}

/// While the search only compares, these are no real registers.
Register RuleSelector::newVirtual() {
  if (IsSearching)
    return plannedRegister();
  return MBB.getParent()->getRegInfo().createVirtualRegister(&GPRRegClass);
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

bool RuleSelector::fillSlots(const Rule &R, const Match &M,
                             MutableArrayRef<Register> Slots,
                             function_ref<bool(Node, Register, bool)> Put) {
  for (unsigned Slot = 0; Slot < R.NumSlots; ++Slot) {
    bool IsKnown = Slots[Slot].isValid();
    if (!IsKnown && !fillSlot(R, Slot, Slots))
      return false;
    if (Slot >= M.Values.size())
      continue;
    Node N = M.Values[Slot];
    // One in a register that does not fit is copied.
    if (!IsKnown && N->Reg)
      N = copyOf(N->Reg);
    if (!Put(N, Slots[Slot], IsKnown))
      return false;
  }
  return true;
}

void RuleSelector::emit(const Rule &R, const Match &M,
                        ArrayRef<Register> Slots) {
  SaveAndRestore Outer(Writing, R.Name);
  if (!R.PseudoOpcode) {
    for (const RuleStep &Step : R.Steps)
      emitStep(Step, Slots, M);
    return;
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
  insert(Desc, Operands, M.Memory, R.Changes, {});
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
  insert(Desc, Operands,
         stepLoadsWord(Step) ? ArrayRef<MachineMemOperand *>()
                             : ArrayRef(M.Memory),
         Step.Unread, Step.NeverRead);
}

/// Tells LLVM that nobody reads what MI writes to these registers. Otherwise it
/// leaves MI where it is, for example in a loop.
static void markDead(MachineInstr &MI, ArrayRef<MCPhysReg> Unread) {
  for (MachineOperand &Operand : MI.all_defs())
    if (is_contained(Unread, Operand.getReg().id()))
      Operand.setIsDead();
}

/// Tells LLVM that MI does not need what is in these registers. LLVM's description of the
/// instruction says for all operators that it reads them. Without this, LLVM would expect
/// an earlier instruction to write them. A wrong mark is dangerous: LLVM could then remove
/// that instruction.
static void markUndefined(MachineInstr &MI, ArrayRef<MCPhysReg> NeverRead) {
  for (MachineOperand &Operand : MI.implicit_operands())
    if (Operand.isUse() && is_contained(NeverRead, Operand.getReg().id()))
      Operand.setIsUndef();
}

void RuleSelector::insert(const MCInstrDesc &Desc,
                          SmallVectorImpl<MachineOperand> &Operands,
                          ArrayRef<MachineMemOperand *> Memory,
                          ArrayRef<MCPhysReg> Unread,
                          ArrayRef<MCPhysReg> NeverRead) {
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
    SaveAndRestore Outer(From);
    From.add(Purpose::TiedCopy);
    // Another way than the planned one could take a register that a later part needs.
    auto Copy = [&] {
      if (Copies.empty())
        return select(copyOf(Input), Result);
      const Way *Planned = Copies.consume_front();
      write(*Planned, copyOf(Input), Result);
      return true;
    };
    if (count_if(Operands, Reads) > 1 || !Copy())
      internalError("no rule can copy a register that an instruction changes "
                    "without changing others",
                    MF.getName());
  }

  MachineInstrBuilder MI = BuildMI(MBB, Position, DL, Desc);
  MI.setMIFlags(Flags);
  From.mark(*MI, Writing);
  for (const MachineOperand &Operand : Operands)
    MI.add(Operand);
  markDead(*MI, Unread);
  markUndefined(*MI, NeverRead);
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
  // Not the rule in the mark of MI: a branch that LLVM built again has no mark.
  Selector.setOrigin(Origin::of(MI));
  Selector.Writing = R->Name;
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
