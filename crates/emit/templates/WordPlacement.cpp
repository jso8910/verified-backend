// Places words such as large constants and addresses near the instructions that
// load them.
//
// Until this pass, the operand of such an instruction is the word's value. The
// pass goes through a function once and puts words where they are still within
// reach: where possible after a jump or return, and otherwise with a jump around
// them. BranchRelaxation runs later and can only add code, so distances here
// count every branch with the most that it can grow to, and before the target of
// each branch the code that restores the registers of a long jump.

#include "InstrInfo.h"
#include "MCTargetDesc/Forms.h"
#include "TargetMachine.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/MC/MCContext.h"
#include "llvm/PassRegistry.h"
#include <algorithm>
#include <utility>

using namespace llvm;
using namespace llvm::@ID@;

namespace {

constexpr int64_t WordSize = 4;
/// Words need not be farther away than this.
constexpr int64_t MaxReach = 1 << 16;
/// Later passes can move a load by a few instructions, into a delay slot.
constexpr int64_t Margin = 4 * MaxInstructionSize;

struct Word {
  MachineOperand Value;
  MCSymbol *Label;
  /// The last position where it can be, and then where it is.
  int64_t Position;
};

/// Words that come inside a block, right after an instruction.
struct Cut {
  MachineInstr *Before;
  SmallVector<Word, 16> Words;
};

/// How far after and before an instruction its word can be.
struct Reach {
  int64_t Forward;
  int64_t Backward;
};

/// The operand for the distance to a word, or null.
MachineOperand *wordOperandOf(MachineInstr &MI) {
  const Form *F = formOf(MI.getOpcode());
  const FormOperand *Operand = F ? wordOperand(*F) : nullptr;
  return Operand ? &MI.getOperand(Operand->position()) : nullptr;
}

void addWord(MachineBasicBlock &MBB, MCSymbol *Label,
             const MachineOperand &Value) {
  const TargetInstrInfo &TII = *MBB.getParent()->getSubtarget().getInstrInfo();
  BuildMI(&MBB, DebugLoc(), TII.get(WORD)).addSym(Label).add(Value);
}

/// Replaces a word's value by its place.
void setWord(MachineOperand &Operand, MCSymbol *Label) {
  Operand.ChangeToMCSymbol(Label);
  Operand.setOffset(0);
}

Reach reachOf(const MachineInstr &MI) {
  const FormOperand &Operand = *wordOperand(*formOf(MI.getOpcode()));
  // The first word that the instruction does not reach, in one direction.
  auto Limit = [&](int64_t Step) {
    // Small distances can be on the wrong side of the PC.
    int64_t Distance = 4 * Step;
    while (std::abs(Distance) < MaxReach &&
           Operand.encodeWord(Distance))
      Distance += Step;
    return std::abs(Distance) - Margin;
  };
  int64_t Step = InstructionAlignment;
  return {std::max<int64_t>(Limit(Step), 0),
          std::max<int64_t>(Limit(-Step), 0)};
}

class @ID@WordPlacement : public MachineFunctionPass {
public:
  static char ID;

  @ID@WordPlacement() : MachineFunctionPass(ID) {}

  StringRef getPassName() const override { return "@ID@ Word Placement"; }

  bool runOnMachineFunction(MachineFunction &MF) override;

private:
  int64_t sizeOf(const MachineInstr &MI) const;
  void measure(MachineFunction &MF);
  void use(MachineInstr &MI);
  bool canWait(int64_t Bytes) const;
  int64_t entrySizeOf(const MachineBasicBlock &MBB) const;
  SmallVector<Word, 16> place();
  void interrupt(MachineBasicBlock &MBB, MachineBasicBlock::iterator Next);
  MachineBasicBlock &split(MachineBasicBlock &MBB);

  const TargetInstrInfo *TII;
  /// The most that BranchRelaxation can add to a branch.
  int64_t Growth;
  /// The most that it can add right before the target of a branch.
  int64_t RestoreSize;
  int64_t JumpSize;
  /// For each block, the bytes from its start to the next place that code does
  /// not run into, with the words that they need.
  DenseMap<const MachineBasicBlock *, int64_t> ToGap;
  int64_t Position;
  SmallVector<Word, 16> Waiting;
  /// With growing positions.
  SmallVector<Word, 32> Placed;
  /// Where the current block is divided when the pass has reached its end.
  SmallVector<Cut, 0> Cuts;
};

} // namespace

void llvm::@ID@::appendWords(MachineBasicBlock &MBB) {
  for (MachineInstr &MI : MBB) {
    MachineOperand *Operand = wordOperandOf(MI);
    if (!Operand || Operand->isMCSymbol())
      continue;
    MCSymbol *Label = MBB.getParent()->getContext().createTempSymbol("word");
    addWord(MBB, Label, *Operand);
    setWord(*Operand, Label);
  }
}

int64_t @ID@WordPlacement::sizeOf(const MachineInstr &MI) const {
  return TII->getInstSizeInBytes(MI) + (MI.isBranch() ? Growth : 0);
}

/// The most bytes that can be between the previous block and the first
/// instruction of this one.
int64_t @ID@WordPlacement::entrySizeOf(const MachineBasicBlock &MBB) const {
  return MBB.getAlignment().value() - 1 +
         int64_t(MBB.pred_size()) * RestoreSize;
}

void @ID@WordPlacement::measure(MachineFunction &MF) {
  MachineBasicBlock &Any = MF.front();
  MachineInstr *Jump =
      BuildMI(&Any, DebugLoc(), TII->get(JUMP)).addMBB(&Any);
  JumpSize = TII->getInstSizeInBytes(*Jump);
  Jump->eraseFromParent();
  // It can add two jumps, and make all three go through a register.
  Growth = 2 * JumpSize;
  RestoreSize = 0;
  auto Measure = [&] {
    ToGap.clear();
    int64_t Size = 0, All = 0;
    for (MachineBasicBlock &MBB : reverse(MF)) {
      if (!MBB.canFallThrough())
        Size = 0;
      int64_t Before = Size;
      Size += entrySizeOf(MBB);
      for (MachineInstr &MI : MBB)
        Size += sizeOf(MI) + (wordOperandOf(MI) ? WordSize : 0);
      ToGap[&MBB] = Size;
      All += Size - Before;
    }
    return All;
  };
  if (!TII->isBranchOffsetInRange(JUMP, alignTo(2 * Measure(), 16))) {
    Growth += 3 * LongJumpSize;
    RestoreSize = LongJumpSize;
  }
  Measure();
}

/// Whether all waiting words can still be placed after so much more code.
bool @ID@WordPlacement::canWait(int64_t Bytes) const {
  int64_t Start = Position + Bytes + JumpSize + WordSize;
  return all_of(Waiting, [&](const Word &W) {
    return Start + int64_t(Waiting.size()) * WordSize <= W.Position;
  });
}

/// Makes a load refer to its word, which is placed already or has to wait.
void @ID@WordPlacement::use(MachineInstr &MI) {
  MachineOperand *Operand = wordOperandOf(MI);
  if (!Operand || Operand->isMCSymbol())
    return;
  Reach Reach = reachOf(MI);
  auto IsSame = [&](const Word &W) {
    return W.Value.isIdenticalTo(*Operand);
  };
  // The positions in Placed only grow. In a long function, most words are already
  // out of reach, so going through all of them for each load would be slow.
  auto InReach = partition_point(Placed, [&](const Word &W) {
    return Position - W.Position > Reach.Backward;
  });
  auto Near = std::find_if(InReach, Placed.end(), IsSame);
  MCSymbol *Label;
  if (Near != Placed.end()) {
    Label = Near->Label;
  } else {
    int64_t Last = Position + Reach.Forward;
    auto Same = find_if(Waiting, IsSame);
    if (Same == Waiting.end()) {
      Label = MI.getMF()->getContext().createTempSymbol("word");
      Waiting.push_back({*Operand, Label, Last});
    } else {
      Label = Same->Label;
      Same->Position = std::min(Same->Position, Last);
    }
  }
  setWord(*Operand, Label);
}

/// Gives all waiting words the next positions, and returns them.
SmallVector<Word, 16> @ID@WordPlacement::place() {
  Position += WordSize - 1;
  for (Word &W : Waiting) {
    W.Position = Position;
    Position += WordSize;
  }
  Placed.append(Waiting);
  return std::exchange(Waiting, {});
}

/// Puts words in a new block.
static void insertWords(MachineBasicBlock &After, ArrayRef<Word> Words) {
  MachineFunction &MF = *After.getParent();
  MachineBasicBlock *Block = MF.CreateMachineBasicBlock();
  MF.insert(std::next(After.getIterator()), Block);
  Block->setAlignment(Align(WordSize));
  for (const Word &W : Words)
    addWord(*Block, W.Label, W.Value);
}

/// Puts words between two blocks, with a jump around them if it is necessary.
static void insertWordsBetween(MachineBasicBlock &Before,
                               MachineBasicBlock &Rest, ArrayRef<Word> Words) {
  // Not canFallThrough(), which is also true if a conditional branch goes to Rest
  // and a jump follows it. A second jump would hide the first from
  // BranchRelaxation, which only looks at the last one.
  if (Before.getLogicalFallThrough())
    Before.getParent()->getSubtarget().getInstrInfo()->insertUnconditionalBranch(
        Before, &Rest, DebugLoc());
  insertWords(Before, Words);
}

/// Places the waiting words before Next. Inside a block, split() inserts them.
void @ID@WordPlacement::interrupt(MachineBasicBlock &MBB,
                                  MachineBasicBlock::iterator Next) {
  Position += JumpSize;
  if (Next == MBB.begin())
    insertWordsBetween(*std::prev(MBB.getIterator()), MBB, place());
  else
    Cuts.push_back({&*std::prev(Next), place()});
}

/// Divides the block at its cuts, and returns its last part.
///
/// Each division moves all instructions after it to a new block, and goes through
/// them to find the live registers. From the last cut to the first, this is only
/// the part up to the next cut, whose live registers are known. In the other order,
/// it would be the whole rest of the block each time. Both give the same blocks.
MachineBasicBlock &@ID@WordPlacement::split(MachineBasicBlock &MBB) {
  MachineBasicBlock *Last = &MBB;
  for (const Cut &C : reverse(Cuts)) {
    MachineBasicBlock *Rest = MBB.splitAt(*C.Before);
    if (Last == &MBB)
      Last = Rest;
    insertWordsBetween(MBB, *Rest, C.Words);
  }
  Cuts.clear();
  return *Last;
}

bool @ID@WordPlacement::runOnMachineFunction(MachineFunction &MF) {
  auto Loads = [](MachineBasicBlock &MBB) {
    return any_of(MBB, [](MachineInstr &MI) { return wordOperandOf(MI); });
  };
  if (none_of(MF, Loads))
    return false;
  TII = MF.getSubtarget().getInstrInfo();
  MF.ensureAlignment(Align(WordSize));
  measure(MF);
  Position = 0;
  Waiting.clear();
  Placed.clear();

  for (auto Block = MF.begin(); Block != MF.end(); ++Block) {
    MachineBasicBlock *MBB = &*Block;
    // Nothing can come between the branches at the end of a block.
    auto After = [&](MachineBasicBlock::iterator I) {
      return I == MBB->end() || I->isTerminator() ? MBB->end() : std::next(I);
    };
    // Whether the words cannot wait until after so many bytes and the instructions
    // at I, which may need a word too.
    auto MustPlace = [&](MachineBasicBlock::iterator I, int64_t Before) {
      int64_t Size = Before + WordSize;
      for (const MachineInstr &MI : make_range(I, After(I)))
        Size += sizeOf(MI);
      return !Waiting.empty() && !canWait(Size);
    };
    // Words before the first instruction also come before the entry of the block.
    // So this has to be decided before Position counts the entry. Otherwise a later
    // load would believe that they are nearer than they are.
    int64_t EntrySize = entrySizeOf(*MBB);
    if (MustPlace(MBB->begin(), EntrySize))
      interrupt(*MBB, MBB->begin());
    Position += EntrySize;
    for (auto I = MBB->begin(); I != MBB->end();) {
      if (MustPlace(I, 0))
        interrupt(*MBB, I);
      auto Next = After(I);
      for (MachineInstr &MI : make_range(I, Next)) {
        use(MI);
        Position += sizeOf(MI);
      }
      I = Next;
    }
    MBB = &split(*MBB);
    Block = MBB->getIterator();
    auto Following = std::next(Block);
    if (Waiting.empty())
      continue;
    bool IsLast = Following == MF.end();
    if (IsLast || (!MBB->canFallThrough() && !canWait(ToGap[&*Following]))) {
      insertWords(*MBB, place());
      ++Block;
    }
  }
  return true;
}

char @ID@WordPlacement::ID = 0;

INITIALIZE_PASS(@ID@WordPlacement, "@NAME@-word-placement",
                "@ID@ Word Placement", false, false)

FunctionPass *llvm::create@ID@WordPlacementPass() {
  return new @ID@WordPlacement();
}
