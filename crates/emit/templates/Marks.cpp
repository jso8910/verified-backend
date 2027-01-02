#include "Marks.h"
#include "MCTargetDesc/Forms.h"
#include "MCTargetDesc/InternalError.h"
#include "MachineFunctionInfo.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/Twine.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/IR/Function.h"
#include "llvm/IR/Metadata.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/ErrorHandling.h"
#include "llvm/Support/raw_ostream.h"

using namespace llvm;
using namespace llvm::@ID@;

static cl::opt<bool>
    MarksRules("@NAME@-test-rule-marks", cl::Hidden,
               cl::desc("Write a symbol with the rule of each instruction"));

/// What the names of the symbols start with. crates/programs/src/measure/mark.rs
/// reads them, and describes what follows.
static constexpr StringLiteral Prefix = "$rule:";

/// The same for the symbols that count. crates/programs/src/measure/time.rs reads them.
static constexpr StringLiteral PrefixOfUses = "$uses:";

/// The same for those with the operations. crates/programs/src/measure/operations.rs reads
/// them, and describes what follows.
static constexpr StringLiteral PrefixOfOperation = "$operation:";
static constexpr StringLiteral PrefixOfCovered = "$covers:";

/// Comes before the number of the root, at the end of a mark.
static constexpr char BeforeRoot = '@';

/// Each of these ends the name of the rule.
static constexpr StringLiteral AfterRule = ":$@";

bool llvm::@ID@::marksRules() { return MarksRules; }

static StringRef purposeName(Purpose P) {
  switch (P) {
  case Purpose::Copy:
    return ":copy";
  case Purpose::TiedCopy:
    return ":tied_copy";
  case Purpose::Spill:
    return ":spill";
  case Purpose::SavedRegister:
    return ":saved_register";
  case Purpose::StackPointer:
    return ":stack_pointer";
  case Purpose::LongJump:
    return ":long_jump";
  }
  llvm_unreachable("covered switch");
}

const MDNode *llvm::@ID@::markOf(const MachineInstr &MI) {
  if (!MarksRules)
    return nullptr;
  // A sanitizer can use the same place for something else.
  MDNode *Node = MI.getPCSections();
  if (!Node || Node->getNumOperands() != 1)
    return nullptr;
  auto *Text = dyn_cast<MDString>(Node->getOperand(0));
  return Text && Text->getString().starts_with(Prefix) ? Node : nullptr;
}

static StringRef textOf(const MDNode &Mark) {
  return cast<MDString>(Mark.getOperand(0))->getString();
}

Origin Origin::of(const MachineInstr &MI) {
  Origin Result;
  if (const MDNode *Mark = markOf(MI)) {
    StringRef Text = textOf(*Mark).drop_front(Prefix.size());
    auto [Before, Root] = Text.split(BeforeRoot);
    Result.Text = Before.substr(Before.find_first_of(AfterRule)).str();
    if (unsigned Number; !Root.empty() && !Root.getAsInteger(10, Number))
      Result.Root = Number;
  }
  return Result;
}

Origin Origin::ofRoot(unsigned Number) {
  Origin Result;
  Result.Root = Number;
  return Result;
}

void Origin::add(Purpose P) {
  if (MarksRules)
    Text += purposeName(P);
}

void Origin::mark(MachineInstr &MI, StringRef Rule) const {
  if (!MarksRules || (Rule.empty() && Text.empty() && !Root))
    return;
  MachineFunction &MF = *MI.getMF();
  LLVMContext &Context = MF.getFunction().getContext();
  std::string Name = (Twine(Prefix) + Rule + Text).str();
  if (Root)
    Name += (Twine(BeforeRoot) + Twine(*Root)).str();
  MI.setPCSections(MF, MDNode::get(Context, MDString::get(Context, Name)));
}

DenseMap<const MachineInstr *, std::string>
llvm::@ID@::takeMarks(MachineFunction &MF) {
  DenseMap<const MachineInstr *, std::string> Marks;
  if (!MarksRules)
    return Marks;
  bool HasRoot = false;
  for (MachineBasicBlock &MBB : MF)
    for (MachineInstr &MI : MBB.instrs()) {
      const MDNode *Mark = markOf(MI);
      if (Mark)
        MI.setPCSections(MF, nullptr);
      // Only rules write these. Jumps, calls and returns are not among them.
      if (!formOf(MI.getOpcode()))
        continue;
      StringRef Name = Mark ? textOf(*Mark) : StringRef(Prefix);
      if (Name.find_first_of(AfterRule, Prefix.size()) == Prefix.size() ||
          Name == Prefix)
        internalError("an instruction does not say which rule wrote it",
                      MF.getName());
      HasRoot |= Name.contains(BeforeRoot);
      Marks[&MI] = Name.str();
    }
  // A function without any code would have the address of the next one, which has operations
  // with the same numbers.
  if (!HasRoot)
    MF.getInfo<@ID@MachineFunctionInfo>()->Operations.clear();
  return Marks;
}

void llvm::@ID@::countUse(MachineFunction &MF, StringRef Rule) {
  if (MarksRules)
    ++MF.getInfo<@ID@MachineFunctionInfo>()->Uses[Rule.str()];
}

void llvm::@ID@::recordOperation(MachineFunction &MF, unsigned Number,
                                 bool IsShared, StringRef Tree) {
  StringRef Uses = IsShared ? ":many:" : ":one:";
  MF.getInfo<@ID@MachineFunctionInfo>()->Operations.push_back(
      (PrefixOfOperation + Twine(Number) + Uses + Tree).str());
}

void llvm::@ID@::recordCovered(MachineFunction &MF, unsigned Root,
                               ArrayRef<unsigned> Operations) {
  std::string Symbol = (PrefixOfCovered + Twine(Root) + ":").str();
  raw_string_ostream OS(Symbol);
  interleave(Operations, OS, ",");
  MF.getInfo<@ID@MachineFunctionInfo>()->Operations.push_back(Symbol);
}

std::vector<std::string> llvm::@ID@::symbolsOf(const MachineFunction &MF) {
  const auto &Info = *MF.getInfo<@ID@MachineFunctionInfo>();
  std::vector<std::string> Symbols;
  for (const auto &[Rule, Count] : Info.Uses)
    Symbols.push_back((Twine(PrefixOfUses) + Rule + ":" + Twine(Count)).str());
  append_range(Symbols, Info.Operations);
  return Symbols;
}
