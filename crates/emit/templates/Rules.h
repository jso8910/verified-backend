// The instruction selection rules as data, and the class that applies them.
//
// A RuleSelector takes a tree of operations and inserts instructions for it. It
// serves instruction selection, and also later passes that need a copy, a
// constant or a stack access. For values in between it creates virtual
// registers. After register allocation only eliminateFrameIndex may do that,
// because LLVM then finds free registers for them. Other passes must call
// useOnly.
//
// If the instructions of a rule pass a value in a fixed register or in flags,
// nothing may come between them. They stay one pseudo-instruction until
// RuleSelector::expand. Until LLVM expands these, no register that only passes
// values within a rule is in use between two instructions, so any rule can be
// applied there. After that, code must call useAfterExpansion.

#ifndef LLVM_LIB_TARGET_@ID@_RULES_H
#define LLVM_LIB_TARGET_@ID@_RULES_H

#include "Marks.h"
#include "llvm/ADT/ArrayRef.h"
#include "llvm/ADT/STLFunctionalExtras.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/CodeGen/LiveRegUnits.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineOperand.h"
#include "llvm/CodeGen/Register.h"
#include "llvm/IR/DebugLoc.h"
#include "llvm/MC/MCRegister.h"
#include <cstdint>
#include <deque>
#include <optional>
#include <utility>

namespace llvm {
class MachineMemOperand;
class MCInstrDesc;
class TargetInstrInfo;
} // namespace llvm

namespace llvm::@ID@ {

/// Stands for a register that a rule does not have.
constexpr uint8_t NoSlot = 0xff;

/// The operations of the rule files, by the same names.
enum class RuleOp : uint8_t { @OPERATIONS@ };

struct RuleOpInfo {
  /// As in the rule files.
  const char *Name;
  bool Commutes;
  bool AccessesMemory;
  /// The comparison with the same result for swapped operands, and the one with
  /// the opposite result. The operation itself if it is not a comparison.
  RuleOp Swapped;
  RuleOp Opposite;
};

const RuleOpInfo &infoOf(RuleOp Op);

/// The operation of the rules that does the same as an instruction of LLVM with
/// this opcode, whose operands are all in registers.
std::optional<RuleOp> operationOf(unsigned Opcode);

/// The opcode of LLVM's operation that does the same for numbers. Op must be one of
/// the operations that have one.
unsigned opcodeOf(RuleOp Op);

inline bool isComparison(RuleOp Op) { return infoOf(Op).Opposite != Op; }

/// A part of a number's calculation, in postfix order.
struct ExprOp {
  enum KindTy : uint8_t {
    Literal,
    /// The pattern's constant with this index.
    Constant,
    Negate,
    Not,
    /// From this many bits.
    SignExtend,
    ZeroExtend,
    Add,
    Sub,
    Mul,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Both,
    Either,
  };
  KindTy Kind;
  int64_t Value;
};

/// A node of a pattern, or of the tree that replaces it. Node 0 is the root.
struct PatternNode {
  enum KindTy : uint8_t {
    Operation,
    /// Any value. Index is its slot.
    Register,
    /// Index is the register.
    Fixed,
    Constant,
    /// The constant Value.
    Literal,
    /// A constant calculated by Number. Only in replacements.
    Computed,
    Symbol,
    Label,
  };
  KindTy Kind;
  RuleOp Op;
  uint8_t FirstChild;
  uint8_t NumChildren;
  uint16_t Index;
  int64_t Value;
  ArrayRef<ExprOp> Number;
};

/// Where an instruction finds or leaves a value.
struct RulePlace {
  /// Whether Index is a register. Otherwise it is a slot, or NoSlot.
  bool IsFixed;
  uint16_t Index;
};

/// Two places that must not be one register, because the values in them are
/// needed at the same time.
struct RuleOverlap {
  RulePlace Written;
  RulePlace Other;
  /// If this has the same register as Other, there is no conflict: then the copy
  /// to Written, which would overwrite Other, is not needed. Can be NoSlot.
  RulePlace Copied;
};

/// An operand of an instruction, in the order of the form's operands.
struct StepOperand {
  enum KindTy : uint8_t {
    Register,
    Number,
    /// The name that assembly writes as this number.
    Named,
    Symbol,
    Label,
    /// The address of a word near the code with this value.
    PoolNumber,
    PoolSymbol,
  };
  KindTy Kind;
  /// See FormRelocation.
  uint8_t Specifier;
  /// The register read, or the index of a symbol or label.
  RulePlace Input;
  RulePlace Output;
  ArrayRef<ExprOp> Expr;
};

struct RuleStep {
  /// Index in forms().
  uint16_t Form;
  ArrayRef<StepOperand> Operands;
  /// The fixed registers that it writes and nobody reads.
  ArrayRef<MCPhysReg> Unread;
  /// The flags that it reads with other operators, but not with its own.
  ArrayRef<MCPhysReg> NeverRead;
};

/// What instructions cost. `Cost` in crates/rules/src/cost.rs explains each number, and
/// both must have the same width.
struct Cost {
  uint32_t Cycles = 0;
  uint32_t Overwritten = 0;
  uint32_t Registers = 0;
  uint32_t Bytes = 0;
  uint32_t Flags = 0;
};

/// The numbers that decide between several rules that fit. `RuleCost` in
/// crates/rules/src/cost.rs calculates them and explains each one.
struct RuleCost {
  /// More is better. The others are better if they are less.
  uint16_t Covered;
  uint16_t Fixed;
  /// 0 for a rewrite, like the numbers below: the cost of its result is not
  /// known here.
  uint32_t Cycles;
  uint16_t Overwritten;
  uint16_t Registers;
  uint16_t Bytes;
  uint16_t Flags;
  /// The rule's place in the rule file. Of ways that are otherwise equal, the first wins.
  uint16_t Position;
};

/// A rule has a slot for each register that it does not fix: first those of the
/// pattern, then the result, then values passed between instructions.
struct Rule {
  const char *Name;
  /// 0 if the rule needs no pseudo-instruction. Rules for which LLVM knows the
  /// same share one. Its first number is the rule's index in the table.
  uint16_t PseudoOpcode;
  /// The size of the pseudo-instruction. For a branch, with the copies that
  /// `insert` may add. They all come before the instruction with the label.
  uint16_t PseudoBytes;
  /// Whether it has a Replacement instead of Steps. So has a `combine` rule.
  bool IsRewrite;
  /// Whether the result can be in the stack pointer. If not, an interrupt between
  /// the instructions could meet a wrong stack pointer.
  bool MovesSP;
  /// The fixed register for the result, or no register.
  MCPhysReg Into;
  /// The other fixed registers that the instructions change, such as flags.
  /// Nobody reads them after the rule.
  ArrayRef<MCPhysReg> Changes;
  uint8_t NumPatternRegisters;
  uint8_t NumConstants;
  uint8_t NumSymbols;
  uint8_t NumLabels;
  uint8_t ResultSlot;
  uint8_t NumSlots;
  /// The pseudo-instruction's operand for each slot.
  ArrayRef<uint8_t> PseudoOperands;
  ArrayRef<RuleOverlap> Overlaps;
  ArrayRef<PatternNode> Pattern;
  ArrayRef<ExprOp> Condition;
  ArrayRef<RuleStep> Steps;
  ArrayRef<PatternNode> Replacement;
  RuleCost Numbers;
  /// Whether this `combine` rule applies only if a hidden option names it.
  bool IsForTests = false;
};

/// Something to select instructions for.
struct SelectNode {
  enum KindTy : uint8_t { Operation, Value, Constant, Symbol, Label };
  KindTy Kind;
  RuleOp Op = RuleOp::Value;
  SmallVector<const SelectNode *, 3> Children;
  SmallVector<MachineMemOperand *, 1> Memory;
  /// The register that has the value already, if there is one.
  Register Reg;
  /// Whether something else needs that register too. Then its value is calculated in
  /// any case.
  bool IsShared = false;
  int64_t Number = 0;
  std::optional<MachineOperand> Target;
};

class RuleSelector {
public:
  using Node = const SelectNode *;

  /// Inserts instructions with these flags before Position.
  RuleSelector(MachineBasicBlock &MBB, MachineBasicBlock::iterator Position,
               const DebugLoc &DL, uint32_t Flags = 0);

  /// Puts values in between in these physical registers, each used once,
  /// instead of virtual ones. If there are none, only rules that need no
  /// register apply.
  void useOnly(ArrayRef<Register> Registers) {
    MakesRegisters = false;
    Free.assign(Registers.begin(), Registers.end());
  }

  /// For code after LLVM has expanded pseudo-instructions. It can be between
  /// the instructions of a rule. So only rules apply that change nothing in use
  /// besides their result. Live has what is in use, or else that is everything.
  void useAfterExpansion(std::optional<LiveRegUnits> Live) {
    IsExpanded = true;
    InUse = std::move(Live);
  }

  /// Says why the instructions are there. This only changes their marks.
  void setOrigin(Origin O) { From = std::move(O); }

  // The selector owns the nodes.
  Node value(Register Reg);
  Node copyOf(Register Reg);
  Node constant(int64_t Number, Register Reg = Register(),
                bool IsShared = false);
  /// A symbol's address or a block, as an instruction's operand. IsAddress says
  /// that a block stands for its address, and not for where to branch.
  Node target(const MachineOperand &Operand, bool IsAddress = false);
  /// If Reg has the result already, rules may use it instead of the operands. IsShared
  /// says that they are not the only ones that need it.
  Node operation(RuleOp Op, ArrayRef<Node> Children,
                 ArrayRef<MachineMemOperand *> Memory = {},
                 Register Reg = Register(), bool IsShared = false);

  /// Puts the value of N in Result, which a store or branch does not have. Takes the
  /// cheapest instructions for the whole expression. Before register allocation,
  /// comparisons and selects only need rules for branches. Returns false, and inserts
  /// nothing, if no rule fits or no register is left.
  bool select(Node N, Register Result = Register());

  /// Whether a rule fits that needs no other register. Inserts nothing.
  bool fits(Node N, Register Result = Register());

  /// Like select, but takes the cheapest way that needs no other register, if there is
  /// one. So no register has to be free if `fits` says so.
  bool selectWithFew(Node N, Register Result);

  /// Ends the block with a branch to True if the comparison Condition is true,
  /// and to False otherwise.
  bool branch(Node Condition, MachineBasicBlock &True,
              MachineBasicBlock &False);

  /// The cost of what select would insert for N, or branch for a branch. Read gets the
  /// registers that these instructions need and do not calculate. Returns nothing if there
  /// is no way, or if the search reached a limit. Inserts nothing.
  std::optional<Cost> price(Node N, Register Result,
                            SmallVectorImpl<Register> &Read);

  /// What a `combine` rule makes of an operation.
  struct Combination {
    const Rule *From;
    /// With new nodes for the operations of the replacement.
    Node Result;
    /// The values that need one number for all uses. The result has them in these
    /// registers, which are only planned.
    SmallVector<std::pair<Register, Node>, 2> Frozen;
    /// The results of the operations that the pattern covers, except the outermost one.
    SmallVector<Register, 4> Covered;
  };

  /// How much a step changes the cycles, and then the bytes. Negative numbers are better.
  using Change = std::pair<int64_t, int64_t>;

  /// Finds the `combine` rule and the match for N that save most, as ChangeOf says, or
  /// nothing if none does. ChangeOf returns nothing if it does not know. If several save
  /// the same, the first one in the order of the rule file wins. Inserts nothing.
  ///
  /// RandomSteps has the rules of the steps that a hidden option for tests made random in
  /// this function. Each is random among the other rules whose change is known. If there is
  /// none, or after some random steps, the cost decides.
  std::optional<Combination>
  combine(Node N, SmallVectorImpl<const Rule *> &RandomSteps,
          function_ref<std::optional<Change>(const Combination &)> ChangeOf);

  /// The number of a register that is not there yet.
  Register plannedRegister();

  /// Whether a rule fits Op with any registers as operands.
  static bool covers(RuleOp Op);

  /// Turns Branch around: the opcode of a rule's branch, and then its operands
  /// without the label. Both the opcode and the number of the rule can change.
  /// Returns false if no rule with the opposite condition can have the operands.
  static bool oppositeBranch(const TargetInstrInfo &TII,
                             MutableArrayRef<MachineOperand> Branch);

  /// Marks what the rule of a branch changes as dead, as for each other rule.
  static void markUnread(MachineInstr &Branch);

  /// Whether each rule with this branch can go this far from its start. LLVM
  /// does not say which rule it is.
  static bool reaches(unsigned Opcode, int64_t Distance);

  /// The size of a rule's pseudo-instruction, or 0 for something else.
  static unsigned bytes(const MachineInstr &MI);

  /// Replaces a rule's pseudo-instruction by its instructions. Returns false if
  /// MI is something else.
  static bool expand(MachineInstr &MI);

  /// Whether a rule changes Reg without naming it as its result.
  static bool changes(Register Reg);

  /// Whether the cheapest way to get a constant or symbol into a register loads a word near
  /// the code. Inserts nothing.
  bool isLoaded(Node N);

  /// Whether no rule that can take part in an addition of a constant to a register changes
  /// anything besides its result. The generator answers this.
  static bool additionsChangeNothingElse();

  /// Whether a rule makes a constant with only this instruction, and it costs at most as
  /// much as each rule that copies a register with one instruction.
  static bool isCheapConstant(unsigned Opcode);

private:
  struct Match;
  struct Way;
  class Search;
  class OldSearch;
  class AnySearch;

  static bool loadsWord(const Way &W);
  /// Returns what Do does while there are no registers for other values.
  bool withoutRegisters(function_ref<bool()> Do);
  bool orAlone(Node N, function_ref<bool(Node, bool &IsLimited)> Try);
  Node alone(Node N);
  /// Like select and branch, but only for the whole expression. IsLimited becomes true
  /// if a limit of the search was reached.
  bool trySelect(Node N, Register Result, bool &IsLimited);
  bool tryBranch(Node Condition, MachineBasicBlock &True,
                 MachineBasicBlock &False, bool &IsLimited);
  void write(const Way &W, Node N, Register Result);
  void writeRule(const Way &W, Node N, Register Result);
  void writeByBranch(const Way &W, Node N, Register Result);
  Node rootOf(Node N);
  Node addition(Node Copy);
  Node opposite(Node Comparison);
  Node negated(Register Comparison);
  Node choice(Node Comparison);
  Node oppositeChoice(Node Choice);
  bool match(const Rule &R, unsigned Index, Node N, Match &M);
  /// Calls Apply with each way in which the rule fits N, until Apply returns
  /// something. Returns the same, or nothing if no way was left.
  std::optional<bool>
  firstMatch(const Rule &R, Node N,
             function_ref<std::optional<bool>(Match &)> Apply);
  /// Gives each value of the rule's replacement for which all uses must get the
  /// same number a register. Put gets those that are not in one yet, or are selected
  /// on their own. Returns false if Put does, or if no register is left.
  bool shareValues(const Rule &R, Match &M,
                   function_ref<bool(Node, Register)> Put);
  Node replacement(const Rule &R, unsigned Index, const Match &M);
  Combination combination(const Rule &R, Node N, Match &M);
  /// Chooses a register for each slot that has none. Put gets each value of the pattern
  /// with its register, and whether that was known. Returns false if Put does, or if no
  /// register is left.
  bool fillSlots(const Rule &R, const Match &M, MutableArrayRef<Register> Slots,
                 function_ref<bool(Node, Register, bool)> Put);
  /// Inserts the rule's instructions, with a register for each slot.
  void emit(const Rule &R, const Match &M, ArrayRef<Register> Slots);
  void emitStep(const RuleStep &Step, ArrayRef<Register> Slots, const Match &M);
  bool keepsOthers(const Rule &R) const;
  bool canHold(const Rule &R, Register Result) const;
  bool fitsRegisters(const Rule &R, const Match &M, Register Result,
                     SmallVectorImpl<Register> &Slots) const;
  /// Memory has the accesses that the instruction can make, and perhaps others of
  /// the wrong kind. Unread has the fixed registers to mark as dead, and NeverRead
  /// those whose value does not matter to the instruction.
  void insert(const MCInstrDesc &Desc, SmallVectorImpl<MachineOperand> &Operands,
              ArrayRef<MachineMemOperand *> Memory, ArrayRef<MCPhysReg> Unread,
              ArrayRef<MCPhysReg> NeverRead);
  /// Returns no register if none is left.
  Register newRegister();
  Register newVirtual();
  /// Chooses a new register for a slot that the rule can use there with those of
  /// the other slots. Returns false if none is left.
  bool fillSlot(const Rule &R, unsigned Slot, MutableArrayRef<Register> Slots);
  Node add(SelectNode N);

  MachineBasicBlock &MBB;
  MachineBasicBlock::iterator Position;
  DebugLoc DL;
  uint32_t Flags;
  std::deque<SelectNode> Nodes;
  /// Whether the search is looking for a copy, which must not need another copy.
  bool IsCopying = false;
  /// Whether the search is comparing ways. Nothing may be inserted then.
  bool IsSearching = false;
  /// The registers of the instructions that `write` would insert.
  struct Noted {
    SmallVector<Register, 8> Read;
    /// Registers of the program that these instructions calculate themselves.
    SmallVector<Register, 2> Calculated;
  };
  /// If this is not null, `write` inserts nothing, and only notes registers here.
  Noted *Notes = nullptr;
  unsigned NumPlanned = 0;
  /// The planned ways of the next copies that `insert` adds.
  ArrayRef<const Way *> Copies;
  bool MakesRegisters = true;
  bool IsExpanded = false;
  std::optional<LiveRegUnits> InUse;
  SmallVector<Register, 16> Free;
  /// For the marks: why the next instructions are there, and the rule that writes them.
  Origin From;
  const char *Writing = "";
};

/// Hard conditions that hidden options make for tests. 0 stands for none.
struct TestConditions {
  /// How many registers can have values, with optimization.
  unsigned Registers = 0;
  /// How much larger each stack frame is.
  unsigned FrameBytes = 0;
  /// How many bytes jumps and branches reach at most. If this is less than some
  /// jumps around a jump need, the compiler does not end.
  unsigned Reach = 0;
  /// LLVM hears that no load or store can add a number to its address.
  bool NoOffsets = false;
};
const TestConditions &testConditions();

/// Prints how the rules treat the constants in a file and exits, if the option
/// for this test is set.
void maybeTestRules();

} // namespace llvm::@ID@

#endif
