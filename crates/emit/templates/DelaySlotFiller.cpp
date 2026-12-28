// Moves the instructions right before a jump, call or return into its delay
// slots. @ID@AsmPrinter puts no-operations in slots that stay free, so this is
// only an optimization, and gives up at the first doubt.

#include "ABI.h"
#include "Idioms.h"
#include "MCTargetDesc/Forms.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "TargetMachine.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetRegisterInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/PassRegistry.h"

using namespace llvm;
using namespace llvm::@ID@;

namespace {

/// What a jump, call or return does before its delay slots run.
struct Effects {
  const TargetInstrInfo &TII;
  const TargetRegisterInfo &TRI;
  SmallVector<Register, 8> Reads;
  SmallVector<Register, 8> Writes;
  bool Loads = false;
  bool Stores = false;

  Effects(const MachineInstr &Branch, const TargetSubtargetInfo &STI)
      : TII(*STI.getInstrInfo()), TRI(*STI.getRegisterInfo()) {
    addImplicit(Branch.getDesc());
    // Those that a call or return has besides are arguments and results. The
    // callee and caller use them, after the slots.
    bool HasOthers = Branch.isCall() || Branch.isReturn();
    for (const MachineOperand &Operand : Branch.operands())
      if (Operand.isReg() && !(HasOthers && Operand.isImplicit()))
        (Operand.isDef() ? Writes : Reads).push_back(Operand.getReg());
    for (const IdiomStep &Step : idiomOf(Branch.getOpcode())) {
      const MCInstrDesc &Desc = TII.get(Step.Opcode);
      addImplicit(Desc);
      for (auto [Index, Operand] : enumerate(Step.Operands))
        if (Operand.Kind == IdiomOperand::Register)
          (Index < Desc.getNumDefs() ? Writes : Reads).push_back(Operand.Value);
    }
  }

  void addImplicit(const MCInstrDesc &Desc) {
    append_range(Reads, Desc.implicit_uses());
    append_range(Writes, Desc.implicit_defs());
    Loads |= Desc.mayLoad();
    Stores |= Desc.mayStore();
  }

  /// Whether MI does the same in a slot as right before.
  bool allow(const MachineInstr &MI) const {
    const MCInstrDesc &Desc = MI.getDesc();
    // A call's return address counts on slots of the size of a no-operation.
    if (!formOf(MI.getOpcode()) || MI.isBundled() || Desc.isCall() ||
        Desc.isTerminator() || Desc.hasDelaySlot() ||
        Desc.hasUnmodeledSideEffects() || Desc.TSFlags >> 2 & 1 ||
        Desc.getSize() != TII.get(nop().getOpcode()).getSize())
      return false;
    if ((MI.mayStore() && (Loads || Stores)) || (MI.mayLoad() && Stores))
      return false;
    return all_of(MI.operands(), [&](const MachineOperand &Operand) {
      if (!Operand.isReg() || !Operand.getReg())
        return true;
      auto Overlaps = [&](Register Reg) {
        return TRI.regsOverlap(Reg, Operand.getReg());
      };
      return Operand.getReg() != Register(ProgramCounter) &&
             none_of(Writes, Overlaps) &&
             !(Operand.isDef() && any_of(Reads, Overlaps));
    });
  }
};

class @ID@DelaySlotFiller : public MachineFunctionPass {
public:
  static char ID;

  @ID@DelaySlotFiller() : MachineFunctionPass(ID) {}

  StringRef getPassName() const override { return "@ID@ Delay Slot Filler"; }

  bool runOnMachineFunction(MachineFunction &MF) override {
    bool Changed = false;
    for (MachineBasicBlock &MBB : MF)
      for (MachineInstr &MI : MBB)
        if (!MI.isBundled())
          Changed |= fill(MBB, MI);
    return Changed;
  }

private:
  bool fill(MachineBasicBlock &MBB, MachineInstr &Branch) {
    unsigned Free = freeDelaySlots(Branch);
    if (Free == 0)
      return false;
    Effects BranchEffects(Branch, MBB.getParent()->getSubtarget());
    MachineBasicBlock::instr_iterator Position = Branch.getIterator();
    unsigned Filled = 0;
    for (; Filled < Free && Position != MBB.instr_begin(); ++Filled) {
      MachineInstr &MI = *std::prev(Position);
      if (!BranchEffects.allow(MI))
        break;
      // Before those that are in slots already, which came after it.
      MI.removeFromParent();
      MBB.insert(std::next(Position), &MI);
      if (!MI.isBundledWithPred())
        MI.bundleWithPred();
      for (MachineBasicBlock::instr_iterator Later = std::next(MI.getIterator());
           Later != MBB.instr_end() && Later->isBundledWithPred(); ++Later)
        for (MachineOperand &Operand : Later->all_uses())
          if (MI.modifiesRegister(Operand.getReg(), &BranchEffects.TRI))
            Operand.setIsInternalRead();
      // LLVM checks a bundle in order. So the branch no longer kills what a slot
      // reads, nor reads the argument or result that a slot computes.
      for (unsigned Index = Branch.getNumOperands(); Index-- > 0;) {
        MachineOperand &Operand = Branch.getOperand(Index);
        if (!Operand.isReg() || !Operand.isUse())
          continue;
        Operand.setIsKill(false);
        if (MI.modifiesRegister(Operand.getReg(), &BranchEffects.TRI))
          Branch.removeOperand(Index);
      }
    }
    return Filled > 0;
  }
};

} // namespace

char @ID@DelaySlotFiller::ID = 0;

INITIALIZE_PASS(@ID@DelaySlotFiller, "@NAME@-delay-slot-filler",
                "@ID@ Delay Slot Filler", false, false)

FunctionPass *llvm::create@ID@DelaySlotFillerPass() {
  return new @ID@DelaySlotFiller();
}
