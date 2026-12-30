// See TrialMarks.h.

#include "TrialMarks.h"
#include "MCTargetDesc/Forms.h"
#include "MachineFunctionInfo.h"
#include "Rules.h"
#include "TargetMachine.h"
#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/Metadata.h"
#include "llvm/PassRegistry.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/raw_ostream.h"

using namespace llvm;
using namespace llvm::@ID@;

namespace {

enum class Kind { None, CFI, MMRA, Heap, Operand, DebugNumber, Table };

cl::opt<Kind> Marks(
    "@NAME@-trial-marks", cl::Hidden, cl::init(Kind::None),
    cl::desc("Where to put marks on the instructions of rules"),
    cl::values(clEnumValN(Kind::None, "none", ""),
               clEnumValN(Kind::CFI, "cfi", "CFI type"),
               clEnumValN(Kind::MMRA, "mmra", "MMRA metadata"),
               clEnumValN(Kind::Heap, "heap", "heap alloc marker"),
               clEnumValN(Kind::Operand, "operand", "metadata operand"),
               clEnumValN(Kind::DebugNumber, "debug-number",
                          "debug instruction number"),
               clEnumValN(Kind::Table, "table", "table by address")));
cl::opt<bool> Report("@NAME@-trial-report", cl::Hidden,
                     cl::desc("Count the marks at the end"));

/// A flag that LLVM does not use. It says that the instruction had a mark, and
/// is independent of the kind of mark.
constexpr uint32_t WasMarked = 1u << 24;

TrialMarks &marksOf(const MachineFunction &MF) {
  return const_cast<MachineFunction &>(MF)
      .getInfo<@ID@MachineFunctionInfo>()
      ->Trial;
}

MDNode *nodeOf(MachineFunction &MF, uint32_t Number) {
  LLVMContext &Context = MF.getFunction().getContext();
  return MDNode::get(Context, ConstantAsMetadata::get(ConstantInt::get(
                                  Type::getInt32Ty(Context), Number)));
}

uint32_t numberOf(const MDNode *Node) {
  return Node ? mdconst::extract<ConstantInt>(Node->getOperand(0))
                    ->getZExtValue()
              : 0;
}

/// The number of the mark on MI, or 0.
uint32_t numberOf(const MachineInstr &MI) {
  switch (Marks) {
  case Kind::None:
    return 0;
  case Kind::CFI:
    return MI.getCFIType();
  case Kind::MMRA:
    return numberOf(MI.getMMRAMetadata());
  case Kind::Heap:
    return numberOf(MI.getHeapAllocMarker());
  case Kind::Operand:
    for (const MachineOperand &Operand : MI.operands())
      if (Operand.isMetadata())
        return numberOf(Operand.getMetadata());
    return 0;
  case Kind::DebugNumber:
    return MI.peekDebugInstrNum();
  case Kind::Table:
    return marksOf(*MI.getMF()).ByAddress.lookup(&MI);
  }
  llvm_unreachable("unknown kind");
}

/// The opcode at a position of a rule, or 0 after its end.
unsigned opcodeAt(const TrialMark &Mark, unsigned Position) {
  ArrayRef<RuleStep> Steps = ruleAt(Mark.Rule).Steps;
  return Position < Steps.size() ? forms()[Steps[Position].Form].Opcode : 0;
}

/// Counts what is left of the marks of each function.
class @ID@TrialReport : public MachineFunctionPass {
public:
  static char ID;

  @ID@TrialReport() : MachineFunctionPass(ID) {}

  StringRef getPassName() const override { return "@ID@ Trial Report"; }

  bool runOnMachineFunction(MachineFunction &MF) override;

private:
  using Position = MachineBasicBlock::const_instr_iterator;

  const TrialMark *markOf(const MachineInstr &MI) const {
    uint32_t Number = numberOf(MI);
    return Number && Number <= All->size() ? &(*All)[Number - 1] : nullptr;
  }

  /// Calls Visit with the next marked instruction after I on each path, and with
  /// null for a path that has none. SkipNested leaves out copies that are inside
  /// a rule.
  template <typename T>
  void next(const MachineBasicBlock &MBB, Position I,
            SmallPtrSetImpl<const MachineBasicBlock *> &Seen, bool SkipNested,
            T Visit) const {
    for (; I != MBB.instr_end(); ++I)
      if (const TrialMark *Mark = markOf(*I);
          Mark && !(SkipNested && Mark->IsNested))
        return Visit(Mark);
    if (MBB.succ_empty())
      return Visit(nullptr);
    for (const MachineBasicBlock *Successor : MBB.successors())
      if (Seen.insert(Successor).second)
        next(*Successor, Successor->instr_begin(), Seen, SkipNested, Visit);
  }

  const std::vector<TrialMark> *All;
};

} // namespace

bool llvm::@ID@::trialMarksRules() { return Marks != Kind::None; }

void llvm::@ID@::trialMark(MachineInstr &MI, const TrialMark &Mark) {
  MachineFunction &MF = *MI.getMF();
  TrialMarks &Trial = marksOf(MF);
  Trial.Marks.push_back(Mark);
  uint32_t Number = Trial.Marks.size();
  MI.setFlags(MI.getFlags() | WasMarked);
  switch (Marks) {
  case Kind::None:
    break;
  case Kind::CFI:
    MI.setCFIType(MF, Number);
    break;
  case Kind::MMRA:
    MI.setMMRAMetadata(MF, nodeOf(MF, Number));
    break;
  case Kind::Heap:
    MI.setHeapAllocMarker(MF, nodeOf(MF, Number));
    break;
  case Kind::Operand:
    MI.addOperand(MF, MachineOperand::CreateMetadata(nodeOf(MF, Number)));
    break;
  case Kind::DebugNumber:
    MI.setDebugInstrNum(Number);
    break;
  case Kind::Table:
    Trial.ByAddress[&MI] = Number;
    break;
  }
}

bool @ID@TrialReport::runOnMachineFunction(MachineFunction &MF) {
  if (!Report)
    return false;
  const TrialMarks &Trial = marksOf(MF);
  All = &Trial.Marks;

  unsigned Instructions = 0, Expected = 0, Marked = 0, Lost = 0, Extra = 0,
           Unknown = 0, Wrong = 0;
  // How often each mark is there.
  std::vector<unsigned> Copies(All->size());
  for (const MachineBasicBlock &MBB : MF)
    for (const MachineInstr &MI : MBB.instrs()) {
      if (!formOf(MI.getOpcode()))
        continue;
      ++Instructions;
      bool Had = MI.getFlags() & WasMarked;
      uint32_t Number = numberOf(MI);
      Expected += Had;
      Marked += Number != 0;
      Lost += Had && !Number;
      Extra += !Had && Number;
      if (!Number)
        continue;
      if (Number > All->size()) {
        ++Unknown;
        continue;
      }
      ++Copies[Number - 1];
      const TrialMark &Mark = (*All)[Number - 1];
      Wrong += opcodeAt(Mark, Mark.Position) != MI.getOpcode();
    }

  // The marks of one use are not always neighbors: a rule can copy an operand
  // between two of its instructions, with another rule.
  struct UseCount {
    unsigned There = 0, Most = 0, Marks = 0;
    bool WasPseudo = false;
  };
  std::vector<UseCount> Uses(Trial.NumUses);
  for (auto [Mark, Count] : zip_equal(*All, Copies)) {
    UseCount &Use = Uses[Mark.Use];
    ++Use.Marks;
    Use.There += Count != 0;
    Use.Most = std::max(Use.Most, Count);
    Use.WasPseudo = Mark.WasPseudo;
  }
  unsigned Emitted = 0, Pseudos = 0, Complete = 0, Gone = 0, GonePseudos = 0,
           Incomplete = 0, IncompletePseudos = 0, Repeated = 0;
  for (const UseCount &Use : Uses) {
    if (!Use.Marks)
      continue;
    ++Emitted;
    Pseudos += Use.WasPseudo;
    if (!Use.There) {
      ++Gone;
      GonePseudos += Use.WasPseudo;
    } else if (Use.There == Use.Marks) {
      ++Complete;
    } else {
      ++Incomplete;
      IncompletePseudos += Use.WasPseudo;
    }
    Repeated += Use.Most > 1;
  }

  // Follows each path from an instruction of a rule to the next one.
  unsigned Follows = 0, SameRule = 0, OtherRule = 0, Broken = 0;
  for (const MachineBasicBlock &MBB : MF)
    for (Position I = MBB.instr_begin(); I != MBB.instr_end(); ++I) {
      const TrialMark *Mark = markOf(*I);
      unsigned Opcode = Mark ? opcodeAt(*Mark, Mark->Position + 1) : 0;
      if (!Opcode)
        continue;
      SmallPtrSet<const MachineBasicBlock *, 8> Seen;
      next(MBB, std::next(I), Seen, !Mark->IsNested, [&](const TrialMark *Next) {
        if (Next && Next->Use == Mark->Use &&
            Next->Position == Mark->Position + 1)
          ++Follows;
        else if (Next && opcodeAt(*Next, Next->Position) == Opcode)
          ++(Next->Rule == Mark->Rule && Next->Position == Mark->Position + 1
                 ? SameRule
                 : OtherRule);
        else
          ++Broken;
      });
    }

  errs() << "trial " << MF.getName() << " instructions=" << Instructions
         << " expected=" << Expected << " marked=" << Marked
         << " lost=" << Lost << " extra=" << Extra << " unknown=" << Unknown
         << " wrong=" << Wrong << " uses=" << Emitted
         << " pseudo-uses=" << Pseudos << " complete=" << Complete
         << " gone=" << Gone << " gone-pseudo=" << GonePseudos
         << " incomplete=" << Incomplete
         << " incomplete-pseudo=" << IncompletePseudos
         << " repeated=" << Repeated << " follows=" << Follows
         << " merged-same-rule=" << SameRule
         << " merged-other-rule=" << OtherRule << " broken=" << Broken << '\n';
  return false;
}

char @ID@TrialReport::ID = 0;

INITIALIZE_PASS(@ID@TrialReport, "@NAME@-trial-report", "@ID@ Trial Report",
                false, false)

FunctionPass *llvm::create@ID@TrialReportPass() {
  return new @ID@TrialReport();
}
