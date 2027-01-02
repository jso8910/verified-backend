#include "InstructionSelector.h"
#include "ABI.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "Operations.h"
#include "RegisterBankInfo.h"
#include "RegisterInfo.h"
#include "Roots.h"
#include "Rules.h"
#include "llvm/CodeGen/GlobalISel/GenericMachineInstrs.h"
#include "llvm/CodeGen/GlobalISel/Utils.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/Support/ErrorHandling.h"

using namespace llvm;
using namespace llvm::@ID@;

namespace {

/// Chooses rules for the operations that the legalizer leaves.
class @ID@InstructionSelector : public InstructionSelector {
  using Node = RuleSelector::Node;

  const @ID@RegisterBankInfo &RBI;
  /// Only for the marks.
  Roots Marked;

public:
  explicit @ID@InstructionSelector(const @ID@RegisterBankInfo &RBI)
      : RBI(RBI) {}

  /// For selectors that TableGen writes.
  void setupGeneratedPerFunctionState(MachineFunction &) override {}

  void setupMF(MachineFunction &MF, GISelValueTracking *VT,
               CodeGenCoverage *CoverageInfo, ProfileSummaryInfo *PSI,
               BlockFrequencyInfo *BFI) override {
    InstructionSelector::setupMF(MF, VT, CoverageInfo, PSI, BFI);
    Marked.start(MF);
  }

  bool select(MachineInstr &MI) override;

private:
  bool becomes(MachineInstr &MI, unsigned Opcode);
  bool selectAccess(GLoadStore &MI, RuleSelector &Selector);
  bool selectBranch(MachineInstr &MI);
  bool selectCopy(MachineInstr &MI);
};

} // namespace

/// Changes MI into an instruction that later passes know. GPR has no stack
/// pointer, and code is only correct because of that: LLVM's coalescer could
/// otherwise put it into a rule's instruction in place of a copy, without
/// checking which registers that instruction overwrites early.
bool @ID@InstructionSelector::becomes(MachineInstr &MI, unsigned Opcode) {
  MachineRegisterInfo &MRI = MF->getRegInfo();
  MI.setDesc(MF->getSubtarget().getInstrInfo()->get(Opcode));
  return all_of(MI.operands(), [&](const MachineOperand &Operand) {
    return !Operand.isReg() || !Operand.getReg().isVirtual() ||
           RBI.constrainGenericRegister(Operand.getReg(), GPRRegClass, MRI);
  });
}

bool @ID@InstructionSelector::selectAccess(GLoadStore &MI,
                                           RuleSelector &Selector) {
  MachineRegisterInfo &MRI = MF->getRegInfo();
  Register Value = MI.getReg(0);
  if (auto Place = frameAddress(MRI, MI.getPointerReg())) {
    const TargetInstrInfo &TII = *MF->getSubtarget().getInstrInfo();
    MachineInstr *Access =
        BuildMI(*MI.getParent(), MI, MI.getDebugLoc(),
                TII.get(accessOf(MI).FrameOpcode))
            .addReg(Value, isa<GStore>(MI) ? RegState() : RegState::Define)
            .addFrameIndex(Place->first)
            .addImm(Place->second)
            .cloneMemRefs(MI);
    Marked.originOf(MI).mark(*Access, "");
    return RBI.constrainGenericRegister(Value, GPRRegClass, MRI);
  }
  return Selector.select(OperationReader(Selector, MRI).access(MI),
                         isa<GStore>(MI) ? Register() : Value);
}

bool @ID@InstructionSelector::selectBranch(MachineInstr &MI) {
  MachineBasicBlock &MBB = *MI.getParent();
  // What follows has been selected already.
  MachineBasicBlock *Otherwise = MBB.getNextNode();
  if (MachineInstr *Jump = MI.getNextNode()) {
    Otherwise = Jump->getOperand(0).getMBB();
    Jump->eraseFromParent();
  }
  RuleSelector Selector(MBB, MBB.end(), MI.getDebugLoc());
  Selector.setOrigin(Marked.originOf(MI));
  Node Condition = OperationReader(Selector, MF->getRegInfo())
                       .condition(MI.getOperand(0).getReg());
  return Selector.branch(Condition, *MI.getOperand(1).getMBB(), *Otherwise);
}

/// LLVM may choose any register for a copy that is left to it, but perhaps no
/// instruction can copy SP to or from each of them. The instruction of a rule
/// limits the choice.
bool @ID@InstructionSelector::selectCopy(MachineInstr &MI) {
  Register To = MI.getOperand(0).getReg();
  Register From = MI.getOperand(1).getReg();
  if (To != StackPointer && From != StackPointer)
    return becomes(MI, TargetOpcode::COPY);
  // Classes of operands can have SP, but a value must never be there.
  for (Register Reg : {To, From})
    if (Reg.isVirtual() &&
        !RBI.constrainGenericRegister(Reg, GPRRegClass, MF->getRegInfo()))
      return false;
  RuleSelector Selector(*MI.getParent(), MI, MI.getDebugLoc());
  if (!Selector.select(Selector.value(From), To))
    return false;
  MI.eraseFromParent();
  return true;
}

bool @ID@InstructionSelector::select(MachineInstr &MI) {
  if (MI.isCopy())
    return selectCopy(MI);
  if (!isPreISelGenericOpcode(MI.getOpcode()))
    return true;

  MachineBasicBlock &MBB = *MI.getParent();
  MachineInstr *Before = MI.getPrevNode();
  RuleSelector Selector(MBB, MI, MI.getDebugLoc());
  Selector.setOrigin(Marked.originOf(MI));
  bool Done = false;
  switch (MI.getOpcode()) {
  case TargetOpcode::G_PHI:
    return becomes(MI, TargetOpcode::PHI);
  // The copy holds one value for all uses, also if LLVM calls the operand
  // poison, as after a shift by 40: an instruction has written some number to
  // its register. Rules never look through this to calculate it again.
  case TargetOpcode::G_FREEZE:
  case TargetOpcode::G_CONSTANT_FOLD_BARRIER:
  case TargetOpcode::G_PTRTOINT:
  case TargetOpcode::G_INTTOPTR:
    return becomes(MI, TargetOpcode::COPY);
  case TargetOpcode::G_BR:
    return becomes(MI, JUMP);
  case TargetOpcode::G_BRINDIRECT: {
    const TargetSubtargetInfo &STI = MF->getSubtarget();
    MI.setDesc(STI.getInstrInfo()->get(JUMP_REGISTER));
    // The jump may name only some registers. If the address must be in another one
    // for its other uses, this copies it.
    constrainSelectedInstRegOperands(MI, *STI.getInstrInfo(),
                                     *STI.getRegisterInfo(), RBI);
    return true;
  }
  case TargetOpcode::G_BRCOND:
    Done = selectBranch(MI);
    break;
  case TargetOpcode::G_GLOBAL_VALUE:
  case TargetOpcode::G_BLOCK_ADDR:
  case TargetOpcode::G_JUMP_TABLE:
  case TargetOpcode::G_CONSTANT_POOL:
    Done = Selector.select(Selector.target(MI.getOperand(1)),
                           MI.getOperand(0).getReg());
    break;
  case TargetOpcode::G_LOAD:
  case TargetOpcode::G_SEXTLOAD:
  case TargetOpcode::G_ZEXTLOAD:
  case TargetOpcode::G_STORE:
    Done = selectAccess(cast<GLoadStore>(MI), Selector);
    break;
  default: {
    Register Result = MI.getOperand(0).getReg();
    MachineRegisterInfo &MRI = MF->getRegInfo();
    if (auto Place = frameAddress(MRI, Result)) {
      const TargetInstrInfo &TII = *MF->getSubtarget().getInstrInfo();
      MachineInstr *Address = BuildMI(MBB, MI, MI.getDebugLoc(),
                                      TII.get(P_FRAME_ADDR), Result)
                                  .addFrameIndex(Place->first)
                                  .addImm(Place->second);
      Marked.originOf(MI).mark(*Address, "");
      Done = RBI.constrainGenericRegister(Result, GPRRegClass, MRI);
      break;
    }
    Node N = OperationReader(Selector, MRI).operation(MI);
    Done = N && Selector.select(N, Result);
  }
  }
  if (!Done)
    return false;
  // Only the instructions of a branch come after it.
  MachineBasicBlock::iterator Place = MI, First = MBB.begin();
  if (Before)
    First = std::next(MachineBasicBlock::iterator(Before));
  Marked.finish(MI, MI.getOpcode() == TargetOpcode::G_BRCOND
                        ? make_range(std::next(Place), MBB.end())
                        : make_range(First, Place));
  MI.eraseFromParent();
  return true;
}

InstructionSelector *
llvm::create@ID@InstructionSelector(const @ID@RegisterBankInfo &RBI) {
  return new @ID@InstructionSelector(RBI);
}
