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
#include <array>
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

/// So many steps are allowed for one expression: operations that the search looks at, and
/// rules that it tries there. Then it takes the best way so far.
constexpr unsigned MaxSteps = 1'000'000;

/// So many rewrites inside each other are not followed further. The work list has the
/// same number.
constexpr unsigned MaxRewrites = @MAX_REWRITES@;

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

/// The operation that calculates N.
RuleSelector::Node RuleSelector::rootOf(Node N) {
  // One that something else calculates too only has to be copied.
  if (N->Kind == SelectNode::Value || (N->Reg && N->IsShared))
    return operation(RuleOp::Copy, value(N->Reg));
  return N->Kind == SelectNode::Operation ? N : operation(RuleOp::Value, N);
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
    if (!canHold(R, Result))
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

//===-- The cheapest way to write an expression ---------------------------===//
//
// The same search as in crates/rules/src/compiler/cheapest.rs, for known constants. Both
// must choose the same rules, because the work list and other parts of the tool ask that
// one. It says more about each step. docs/decisions.md, "Choosing by the cost of whole
// expressions", has the order and what counts.

/// How to write one expression. This names no nodes, only the rules and how each one
/// matches, so it is right for every expression with the same description.
struct RuleSelector::Way {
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
};

namespace {

/// An operation with everything that decides which ways there are, and nothing else. So
/// two of them are equal exactly if they are the same operation for the search.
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
  /// The same node as an operation before. An equal one is not enough, because a rule
  /// can name a value twice only if it is the same one.
  AgainPart,
  /// The next part has its value in this register too, which was there before.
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
};

int64_t partOf(PartTy Kind, int64_t Value = 0) {
  static_assert(RewritesPart < 16);
  return Value * 16 + Kind;
}

/// Ways that did not count only because of what is around an operation.
struct LeftOut {
  /// The outermost open operation that one of them came back to.
  size_t BackTo = SIZE_MAX;
  /// Whether one needed more rewrites inside each other than the limit.
  bool IsLimited = false;

  void add(const LeftOut &Other) {
    BackTo = std::min(BackTo, Other.BackTo);
    IsLimited |= Other.IsLimited;
  }
};

/// What the search depended on since it started for the innermost operation.
struct Looked {
  LeftOut Left;
  /// The most rewrites that were inside each other.
  unsigned Rewrites = 0;
};

/// Everything that decides between two ways. The least one is the best.
auto orderOf(const Rule &Outer, const Cost &Sum) {
  const RuleCost &C = Outer.Numbers;
  return std::tuple(Sum.Cycles, Sum.Registers, Sum.Bytes, Sum.Flags,
                    -int(C.Covered), -int(C.Fixed), C.Position);
}

Cost costOf(const Rule &R) {
  const RuleCost &C = R.Numbers;
  return {C.Cycles, C.Registers, C.Bytes, C.Flags};
}

/// The node is in a register, or something else puts it there.
bool isThere(const SelectNode &N) {
  return N.Kind == SelectNode::Value || (N.Reg && N.IsShared);
}

/// Whether a rule treats both alike wherever it finds them.
bool isSameNode(const SelectNode *A, const SelectNode *B) {
  return A == B || (A->Reg && A->Reg == B->Reg);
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

/// The rules for an operation. If its values cost nothing, the first one is the best.
ArrayRef<uint16_t> cheapFirst(RuleOp Op) {
  static const std::vector<std::vector<uint16_t>> Sorted = [] {
    std::vector<std::vector<uint16_t>> All;
    for (ArrayRef<uint16_t> Indexes : RulesByOperation) {
      All.emplace_back(Indexes);
      llvm::sort(All.back(), [](uint16_t A, uint16_t B) {
        return orderOf(Rules[A], costOf(Rules[A])) <
               orderOf(Rules[B], costOf(Rules[B]));
      });
    }
    return All;
  }();
  return Sorted[unsigned(Op)];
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
    /// Nothing else may be tried instead of the rules, see apply.
    bool IsFinal = false;
  };

  struct Question {
    Node Root;
    Register Result;
    Description Parts;
  };

  /// An answer that does not depend on what is around the operation.
  struct Known {
    const Way *Best;
    LeftOut Left;
    /// How many more rewrites were inside each other while looking for it.
    unsigned Rewrites;
    /// Which registers are still free.
    SmallVector<Register, 0> Free;
  };

  /// The operations for which rules are being compared, the outermost one first.
  SmallVector<const Description *, 16> Open;
  Looked Look;
  using Answers = std::unordered_map<Description, Known, HashOfDescription>;
  Answers Remembered;
  /// See canWrite.
  std::unordered_map<Description, bool, HashOfDescription> ByRules;
  bool IsStrict = false;
  /// How many rewrites are being followed inside each other.
  unsigned Rewrites = 0;
  unsigned Steps = 0;

public:
  explicit Search(RuleSelector &Selector) : Selector(Selector) {}

  /// The best way to write N, or null.
  const Way *best(Node N, Register Result);
  /// The same for a branch if Condition is true. If only one that branches if it is not
  /// true can be written, IsOpposite says so.
  const Way *bestBranch(Node Condition, Node Label, bool &IsOpposite);

  /// Lists the rules of a way in the order of their instructions.
  static void print(const Way &W, raw_ostream &OS);
  unsigned steps() const { return Steps; }

private:
  bool isOver() const { return Steps > MaxSteps; }
  Question ask(Node Root, Register Result);
  void describe(Node N, Description &Parts, SmallVectorImpl<Node> &Operations,
                SmallVectorImpl<Register> &Registers);
  Found leaveOut(LeftOut Left);
  const Way *make(Way W);
  Found cheapest(Node N, Register Result);
  std::optional<Found> recall(Question &Q);
  Found compare(const Question &Q);
  Found fallBack(const Question &Q, LeftOut Left);
  Found byBranch(Node Choice, LeftOut Left);
  Found branch(Node Condition, Node Label, LeftOut Left, bool &IsOpposite);
  Found apply(const Question &Q, LeftOut Left);
  bool canWrite(const Question &Q);
  Found cheapestRule(const Question &Q);
  Found insertRule(const Rule &R, const Match &M, MutableArrayRef<Register> Slots);
  bool addCopies(const Rule &R, SmallVector<Register, 8> Slots, Way &W,
                 LeftOut &Left);
  Found follow(const Rule &R, Match M, Register Result);
  bool addPart(Way &W, const Found &Part, LeftOut &Left);
};

static void addCost(Cost &Sum, const Cost &Other) {
  bool Overflows = false;
  auto Add = [&](uint32_t &To, uint32_t From) {
    To += From;
    Overflows |= To < From;
  };
  Add(Sum.Cycles, Other.Cycles);
  Add(Sum.Registers, Other.Registers);
  Add(Sum.Bytes, Other.Bytes);
  Add(Sum.Flags, Other.Flags);
  // A small sum could win.
  if (Overflows)
    internalError("the instructions for an expression cost too much to count");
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
  addCost(W.Sum, Part.Best->Sum);
  return true;
}

RuleSelector::Search::Found RuleSelector::Search::leaveOut(LeftOut Left) {
  Look.Left.add(Left);
  return {nullptr, Left};
}

void RuleSelector::Search::describe(Node N, Description &Parts,
                                    SmallVectorImpl<Node> &Operations,
                                    SmallVectorImpl<Register> &Registers) {
  auto Describe = [&](Register Reg) {
    if (Reg.isPhysical())
      return partOf(PhysicalPart, Reg.id());
    auto *Place = find(Registers, Reg);
    if (Place == Registers.end()) {
      Registers.push_back(Reg);
      Place = &Registers.back();
    }
    return partOf(VirtualPart, Place - Registers.begin());
  };
  auto *Same =
      find_if(Operations, [&](Node Other) { return isSameNode(Other, N); });
  if (Same != Operations.end()) {
    Parts.push_back(partOf(AgainPart, Same - Operations.begin()));
    return;
  }
  bool IsRoot = Operations.empty();
  if (N->Reg && N->IsShared && !IsRoot)
    Parts.push_back(partOf(SharedPart));
  switch (N->Kind) {
  case SelectNode::Operation:
    if (N->Reg && !IsRoot) {
      auto *Place = find(Registers, N->Reg);
      if (Place != Registers.end())
        Parts.push_back(partOf(WithRegisterPart, Place - Registers.begin()));
      if (N->Op == RuleOp::Add && N->Children[1]->Kind == SelectNode::Constant)
        Parts.push_back(partOf(InProgramPart));
    }
    Operations.push_back(N);
    Parts.push_back(partOf(OperationPart, unsigned(N->Op)));
    for (Node Child : N->Children)
      describe(Child, Parts, Operations, Registers);
    return;
  case SelectNode::Value:
    Parts.push_back(Describe(N->Reg));
    return;
  case SelectNode::Constant:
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
  if (!Result) {
    Q.Parts.push_back(partOf(NoResultPart));
  } else if (Result.isPhysical()) {
    Q.Parts.push_back(partOf(PhysicalPart, Result.id()));
  } else {
    Registers.push_back(Result);
    Q.Parts.push_back(partOf(VirtualPart, 0));
  }
  describe(Root, Q.Parts, Operations, Registers);
  return Q;
}

RuleSelector::Search::Found RuleSelector::Search::cheapest(Node N,
                                                           Register Result) {
  if (isThere(*N) && !Result.isPhysical()) {
    if (N->Reg.isVirtual() || !Result)
      return {&Here};
    // Only a rule may copy the stack pointer.
    Found Copy = compare(
        ask(Selector.operation(RuleOp::Copy, Selector.value(N->Reg)), Result));
    if (!Copy.Best)
      return Copy;
    Way Copied;
    Copied.Parts.push_back(Copy.Best);
    return {make(std::move(Copied))};
  }
  ++Steps;
  Question Q = ask(Selector.rootOf(N), Result);
  if (std::optional<Found> Answer = recall(Q))
    return *Answer;
  Looked Outside = std::exchange(Look, Looked{{}, Rewrites});
  Found Answer = compare(Q);
  Looked Inside = std::exchange(Look, Outside);
  Look.Left.add(Inside.Left);
  Look.Rewrites = std::max(Look.Rewrites, Inside.Rewrites);
  // Otherwise, there can be a better way when the outer operation is not open.
  if (Inside.Left.BackTo >= Open.size()) {
    if (Inside.Left.IsLimited)
      Q.Parts.front() = partOf(RewritesPart, Rewrites);
    // What came back only came back to the operation itself.
    Remembered[std::move(Q.Parts)] = {
        Answer.Best,
        {SIZE_MAX, Answer.Left.IsLimited},
        Inside.Rewrites - Rewrites,
        SmallVector<Register, 0>(ArrayRef(Selector.Free))};
  }
  return Answer;
}

/// The best way from before, if it is the best one here too.
std::optional<RuleSelector::Search::Found>
RuleSelector::Search::recall(Question &Q) {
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
    if (!IsLimited && Most > MaxRewrites)
      continue;
    Look.Left.IsLimited |= IsLimited;
    Look.Rewrites = std::max(Look.Rewrites, Most);
    Selector.Free.assign(K.Free.begin(), K.Free.end());
    return Found{K.Best, K.Left};
  }
  return std::nullopt;
}

/// Looks for the best way to write an operation, first with rules.
RuleSelector::Search::Found
RuleSelector::Search::compare(const Question &Q) {
  // Costs are never negative, so a way that comes back to an operation that is still
  // open is never cheaper than the rest of that way alone.
  auto *Same = find_if(
      Open, [&](const Description *Other) { return *Other == Q.Parts; });
  if (Same != Open.end())
    return leaveOut({size_t(Same - Open.begin())});
  Open.push_back(&Q.Parts);
  Found Answer = apply(Q, {});
  if (!Selector.IsCopying && !Answer.Best && !Answer.IsFinal)
    Answer = fallBack(Q, Answer.Left);
  Answer.IsFinal = false;
  Open.pop_back();
  return Answer;
}

/// What to do if no rule fits: these have no pattern, but are always right.
RuleSelector::Search::Found
RuleSelector::Search::fallBack(const Question &Q, LeftOut Left) {
  Node N = Q.Root;
  // A way with these parts, whose costs are added.
  auto By = [&](Way::KindTy Kind, ArrayRef<const Way *> Parts) -> Found {
    Way W;
    W.Kind = Kind;
    for (const Way *Part : Parts)
      addPart(W, {Part}, Left);
    return {make(std::move(W))};
  };
  auto Failed = [&](Found Answer) {
    Answer.Left.add(Left);
    return Answer;
  };
  if (N->Op == RuleOp::Copy) {
    // An instruction that copies may not be able to name a register such as the
    // stack pointer, where one that adds can.
    Selector.IsCopying = true;
    Node Sum = Selector.operation(RuleOp::Add,
                                  {N->Children[0], Selector.constant(0)});
    Found Answer = apply(ask(Sum, Q.Result), Left);
    Selector.IsCopying = false;
    if (Answer.Best)
      return By(Way::ByAddition, Answer.Best);
    // The value can be in any register already, so another copy changes nothing.
    if (Answer.IsFinal || N->Children[0]->Reg.isVirtual())
      return Answer;
    Left = Answer.Left;
  }
  if (isComparison(N->Op)) {
    Register Opposite = Selector.newRegister();
    if (!Opposite)
      return {nullptr, Left};
    Found Answer = apply(ask(Selector.opposite(N), Opposite), Left);
    if (Answer.Best) {
      Found Negated = cheapest(Selector.negated(Opposite), Q.Result);
      if (!Negated.Best)
        return Negated;
      return By(Way::ByOpposite, {Answer.Best, Negated.Best});
    }
    if (Answer.IsFinal)
      return Answer;
    Left = Answer.Left;
    Answer = cheapest(Selector.choice(N), Q.Result);
    return Answer.Best ? By(Way::BySelect, Answer.Best) : Failed(Answer);
  }
  if (N->Op == RuleOp::Select) {
    Found Answer = apply(ask(Selector.oppositeChoice(N), Q.Result), Left);
    if (Answer.Best)
      return By(Way::ByOppositeSelect, Answer.Best);
    return Answer.IsFinal ? Answer : byBranch(N, Answer.Left);
  }
  // Perhaps only a copy can write the result's register.
  if (!Q.Result.isPhysical())
    return {nullptr, Left};
  Register Value = Selector.newRegister();
  if (!Value)
    return {nullptr, Left};
  Found First = cheapest(N, Value);
  if (!First.Best)
    return Failed(First);
  Found Second = cheapest(Selector.value(Value), Q.Result);
  return Second.Best ? By(Way::ByCopy, {First.Best, Second.Best}) : Second;
}

/// The values that the branch needs, the branch and a copy.
RuleSelector::Search::Found RuleSelector::Search::byBranch(Node Choice,
                                                           LeftOut Left) {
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
  bool IsOpposite;
  SelectNode Label;
  Label.Kind = SelectNode::Label;
  Found Branch = branch(Selector.operation(Condition->Op, Compared),
                        Selector.add(std::move(Label)), Left, IsOpposite);
  if (!Branch.Best)
    return Branch;
  Node Copy =
      Selector.operation(RuleOp::Copy, Selector.value(Selector.newVirtual()));
  Found Copied = cheapest(Copy, Selector.newVirtual());
  if (!Copied.Best)
    return Copied;
  addCost(W.Sum, Branch.Best->Sum);
  addCost(W.Sum, Copied.Best->Sum);
  return {make(std::move(W))};
}

RuleSelector::Search::Found
RuleSelector::Search::branch(Node Condition, Node Label, LeftOut Left,
                             bool &IsOpposite) {
  IsOpposite = false;
  Found Answer = apply(
      ask(Selector.operation(RuleOp::Branch, {Condition, Label}), Register()),
      Left);
  if (Answer.Best || Answer.IsFinal)
    return Answer;
  IsOpposite = true;
  Node Opposite = Selector.opposite(Condition);
  return apply(
      ask(Selector.operation(RuleOp::Branch, {Opposite, Label}), Register()),
      Answer.Left);
}

/// The cheapest way with a rule for this very operation. If there is none, the caller
/// tries something else, such as the opposite condition or a branch.
///
/// Such a last resort never wins against a rule. But a rule can have no way only because
/// it leads back to something that is open. Then the operation has no way here at all:
/// the last resort could be cheaper, and the cost would depend on where the search
/// started. So canWrite decides, for which nothing is around the operation.
RuleSelector::Search::Found
RuleSelector::Search::apply(const Question &Q, LeftOut Left) {
  RuleOp Op = Q.Root->Op;
  bool HasLastResort = Q.Result.isPhysical() || Op == RuleOp::Branch ||
                       Op == RuleOp::Copy || Op == RuleOp::Select ||
                       isComparison(Op);
  if (HasLastResort && !IsStrict && !canWrite(Q))
    return {nullptr, Left};
  Found Answer = cheapestRule(Q);
  Answer.Left.add(Left);
  if (!HasLastResort)
    return Answer;
  if (!IsStrict) {
    Answer.IsFinal = true;
  } else {
    // The innermost open operation is this one, or the one that this is a last resort
    // of. There is none around a branch of the program.
    size_t Itself = Open.empty() ? 0 : Open.size() - 1;
    Answer.IsFinal = Answer.Left.BackTo < Itself ||
                     (Answer.Left.IsLimited && Rewrites > 0);
  }
  // After too many steps, any way will do.
  Answer.IsFinal &= !isOver();
  return Answer;
}

/// Whether rules can write an operation if nothing is around it, except the operation
/// that it is a last resort of.
///
/// The operations inside may need a last resort too. While this looks for an answer, one
/// is only taken if it depends on nothing that is open. Otherwise, two operations that
/// only lead to each other would each have a way if the other one has none. So neither
/// has one, and each takes its own last resort.
///
/// Nothing that was found before may be used, because the answer would then depend on
/// what was asked before.
bool RuleSelector::Search::canWrite(const Question &Q) {
  const Description *Around = Open.empty() ? nullptr : Open.back();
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
  Looked Outside = std::exchange(Look, {});
  Answers Others = std::exchange(Remembered, {});
  SmallVector<const Description *, 16> Outer = std::exchange(Open, {});
  if (Around)
    Open.push_back(Around);
  bool CanWrite = cheapestRule(Q).Best;
  Open = std::move(Outer);
  Remembered = std::move(Others);
  Look = Outside;
  ByRules.emplace(std::move(Asked), CanWrite);
  return CanWrite;
}

/// The cheapest way that starts with a rule for this very operation, or none.
RuleSelector::Search::Found
RuleSelector::Search::cheapestRule(const Question &Q) {
  // What `compare` looks at is open already. What it falls back to is not.
  bool IsNew = Open.empty() || *Open.back() != Q.Parts;
  if (IsNew)
    Open.push_back(&Q.Parts);
  Found Answer;
  SmallVector<Register, 16> Before = Selector.Free, After = Before;
  for (uint16_t Index : cheapFirst(Q.Root->Op)) {
    const Rule &R = Rules[Index];
    // The values can only add to the cost of the rule.
    auto CanWin = [&] {
      if (!Answer.Best)
        return true;
      // Any way answers canWrite. After too many steps, it does here too.
      return !IsStrict && !isOver() &&
             orderOf(R, costOf(R)) <
                 orderOf(*Answer.Best->Outer, Answer.Best->Sum);
    };
    if (!CanWin())
      break;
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
      } else if (!Answer.Best ||
                 orderOf(R, Next.Best->Sum) <
                     orderOf(*Answer.Best->Outer, Answer.Best->Sum)) {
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
RuleSelector::Search::Found
RuleSelector::Search::insertRule(const Rule &R, const Match &M,
                                 MutableArrayRef<Register> Slots) {
  Way W;
  W.Kind = Way::ByRule;
  W.Outer = &R;
  W.Swaps = M.Swaps;
  W.Sum = costOf(R);
  LeftOut Left;
  for (unsigned Slot = 0; Slot < R.NumSlots; ++Slot) {
    Node N = Slot < M.Values.size() ? M.Values[Slot] : nullptr;
    bool IsKnown = Slots[Slot].isValid();
    if (!IsKnown && !Selector.fillSlot(R, Slot, Slots))
      return {};
    if (!N)
      continue;
    if (IsKnown && isThere(*N)) {
      W.Parts.push_back(nullptr);
      continue;
    }
    // One in a register that does not fit is copied.
    if (!IsKnown && N->Reg)
      N = Selector.operation(RuleOp::Copy, Selector.value(N->Reg));
    if (!addPart(W, cheapest(N, Slots[Slot]), Left))
      return {nullptr, Left};
  }
  if (!addCopies(R, SmallVector<Register, 8>(Slots.begin(), Slots.end()), W, Left))
    return {nullptr, Left};
  return {make(std::move(W))};
}

/// The copies that RuleSelector::insert adds after register allocation, when the rule is
/// inserted and when it is expanded.
bool RuleSelector::Search::addCopies(const Rule &R,
                                     SmallVector<Register, 8> Slots, Way &W,
                                     LeftOut &Left) {
  MachineFunction &MF = *Selector.MBB.getParent();
  if (MF.getRegInfo().isSSA())
    return true;
  auto Copy = [&](Register From, Register To) {
    Found Part = cheapest(Selector.value(From), To);
    if (Part.Best)
      addCost(W.Sum, Part.Best->Sum);
    else
      Left = Part.Left;
    return Part.Best != nullptr;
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
      if (!Copy(Slots[Slot], To))
        return false;
      Slots[Slot] = To;
    }
  }
  // The same as in `expand`.
  bool IsPseudo = R.PseudoOpcode;
  SaveAndRestore Makes(Selector.MakesRegisters,
                       Selector.MakesRegisters && !IsPseudo);
  SaveAndRestore Free(Selector.Free);
  SaveAndRestore Expanded(Selector.IsExpanded, Selector.IsExpanded || IsPseudo);
  std::optional<LiveRegUnits> InUse;
  if (IsPseudo) {
    Selector.Free.clear();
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
        Done = Copy(From, To);
    }
    if (IsPseudo)
      Selector.InUse.reset();
  }
  if (IsPseudo)
    std::swap(InUse, Selector.InUse);
  return Done;
}

/// The cheapest way that starts with a rewrite. One with more rewrites inside each other
/// than the limit does not count.
RuleSelector::Search::Found
RuleSelector::Search::follow(const Rule &R, Match M, Register Result) {
  if (Rewrites >= MaxRewrites)
    return leaveOut({SIZE_MAX, true});
  SaveAndRestore Depth(Rewrites, Rewrites + 1);
  Way W;
  W.Kind = Way::ByRule;
  W.Outer = &R;
  W.Swaps = M.Swaps;
  LeftOut Left;
  for (auto [Index, Value] : enumerate(M.Values)) {
    if (!needsOneValue(R, Index, *Value) || Value->Kind == SelectNode::Value)
      continue;
    Register Reg = Value->Reg ? Value->Reg : Selector.newRegister();
    if (!Reg)
      return {};
    if (!addPart(W, cheapest(Value, Reg), Left))
      return {nullptr, Left};
    Value = Selector.value(Reg);
  }
  if (!addPart(W, cheapest(Selector.replacement(R, 0, M), Result), Left))
    return {nullptr, Left};
  return {make(std::move(W))};
}

const RuleSelector::Way *RuleSelector::Search::best(Node N, Register Result) {
  SaveAndRestore Before(Selector.Free);
  SaveAndRestore Searching(Selector.IsSearching, true);
  return cheapest(N, Result).Best;
}

const RuleSelector::Way *
RuleSelector::Search::bestBranch(Node Condition, Node Label,
                                 bool &IsOpposite) {
  SaveAndRestore Before(Selector.Free);
  SaveAndRestore Searching(Selector.IsSearching, true);
  return branch(Condition, Label, {}, IsOpposite).Best;
}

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

/// Prints the best way that Find returns, for a test.
void RuleSelector::printCosts(function_ref<const Way *(Search &)> Find) {
  Search Search(*this);
  const Way *W = Find(Search);
  errs() << "costs " << MBB.getParent()->getName() << " in " << Search.steps()
         << " steps:";
  if (W) {
    errs() << ' ' << W->Sum.Cycles << ' ' << W->Sum.Registers << ' '
           << W->Sum.Bytes << ' ' << W->Sum.Flags;
    Search::print(*W, errs());
  }
  errs() << '\n';
}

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

bool RuleSelector::branch(Node Condition, MachineBasicBlock &True,
                          MachineBasicBlock &False) {
  if (TestCosts)
    printCosts([&](Search &Search) {
      bool IsOpposite;
      Node Label = target(MachineOperand::CreateMBB(&True));
      return Search.bestBranch(Condition, Label, IsOpposite);
    });
  SaveAndRestore Nested(IsNested, true);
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

bool RuleSelector::select(Node N, Register Result) {
  if (TestCosts && !IsNested)
    printCosts([&](Search &Search) { return Search.best(N, Result); });
  SaveAndRestore Nested(IsNested, true);
  N = rootOf(N);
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
      return select(negated(Opposite), Result);
    return select(choice(N), Result);
  }
  if (N->Op == RuleOp::Select)
    return applyRules(oppositeChoice(N), Result) ||
           selectByBranch(N, Result);
  // Perhaps only a copy can write the result's register.
  if (!Result.isPhysical())
    return false;
  Register Value = newRegister();
  return Value && select(N, Value) && select(value(Value), Result);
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
    return newVirtual();
  }
  if (Free.empty())
    return Register();
  Register Reg = Free.front();
  Free.erase(Free.begin());
  return Reg;
}

/// While the search only compares, these are no real registers.
Register RuleSelector::newVirtual() {
  if (IsSearching)
    return Register::index2VirtReg((1u << 30) + NumPlanned++);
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
