#include "Marks.h"
#include "MCTargetDesc/Forms.h"
#include "MCTargetDesc/InternalError.h"
#include "MachineFunctionInfo.h"
#include "llvm/ADT/Twine.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/IR/Function.h"
#include "llvm/IR/Metadata.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/ErrorHandling.h"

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

static MDNode *markOf(const MachineInstr &MI) {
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
    Result.Text = Text.substr(Text.find_first_of(":$")).str();
  }
  return Result;
}

void Origin::add(Purpose P) {
  if (MarksRules)
    Text += purposeName(P);
}

void Origin::mark(MachineInstr &MI, StringRef Rule) const {
  if (!MarksRules || (Rule.empty() && Text.empty()))
    return;
  MachineFunction &MF = *MI.getMF();
  LLVMContext &Context = MF.getFunction().getContext();
  std::string Name = (Twine(Prefix) + Rule + Text).str();
  MI.setPCSections(MF, MDNode::get(Context, MDString::get(Context, Name)));
}

DenseMap<const MachineInstr *, std::string>
llvm::@ID@::takeMarks(MachineFunction &MF) {
  DenseMap<const MachineInstr *, std::string> Marks;
  if (!MarksRules)
    return Marks;
  for (MachineBasicBlock &MBB : MF)
    for (MachineInstr &MI : MBB.instrs()) {
      const MDNode *Mark = markOf(MI);
      if (Mark)
        MI.setPCSections(MF, nullptr);
      // Only rules write these. Jumps, calls and returns are not among them.
      if (!formOf(MI.getOpcode()))
        continue;
      StringRef Name = Mark ? textOf(*Mark) : StringRef(Prefix);
      if (Name.find_first_of(":$", Prefix.size()) == Prefix.size() ||
          Name == Prefix)
        internalError("an instruction does not say which rule wrote it",
                      MF.getName());
      Marks[&MI] = Name.str();
    }
  return Marks;
}

void llvm::@ID@::countUse(MachineFunction &MF, StringRef Rule) {
  if (MarksRules)
    ++MF.getInfo<@ID@MachineFunctionInfo>()->Uses[Rule.str()];
}

std::vector<std::string>
llvm::@ID@::symbolsOfUses(const MachineFunction &MF) {
  std::vector<std::string> Symbols;
  for (const auto &[Rule, Count] : MF.getInfo<@ID@MachineFunctionInfo>()->Uses)
    Symbols.push_back((Twine(PrefixOfUses) + Rule + ":" + Twine(Count)).str());
  return Symbols;
}
