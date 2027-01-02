// Stack frames, spills and copies. All instructions come from the rules.

#include "FrameLowering.h"
#include "InstrInfo.h"
#include "MCTargetDesc/InternalError.h"
#include "MachineFunctionInfo.h"
#include "RegisterInfo.h"
#include "Rules.h"
#include "Subtarget.h"
#include "Unsupported.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/CodeGen/LiveRegUnits.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFrameInfo.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/MachineRegisterInfo.h"
#include "llvm/CodeGen/RegisterScavenging.h"
#include "llvm/Support/MathExtras.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/Target/TargetOptions.h"
#include <utility>

using namespace llvm;
using namespace llvm::@ID@;

namespace {

/// More than most instructions take in the end.
constexpr int64_t MaxExpandedSize = 32;

RuleSelector::Node addConstant(RuleSelector &Selector, Register Reg,
                               int64_t Number) {
  return Selector.operation(RuleOp::Add,
                            {Selector.value(Reg), Selector.constant(Number)});
}

/// Adds Amount to SP before I. Uses only free registers, because the
/// scavenger's slots are not at their places while SP changes.
void adjustStack(MachineBasicBlock &MBB, MachineBasicBlock::iterator I,
                 const DebugLoc &DL, int64_t Amount, uint32_t Flags) {
  auto Adjust = [&](int64_t Step, ArrayRef<Register> Free) {
    RuleSelector Selector(MBB, I, DL, Flags);
    Selector.useOnly(Free);
    Selector.setOrigin(Origin(Purpose::StackPointer));
    return Selector.select(addConstant(Selector, StackPointer, Step),
                           StackPointer);
  };
  if (Amount == 0 || Adjust(Amount, {}))
    return;
  bool IsFirst = I == MBB.begin();
  MachineBasicBlock::iterator Before = IsFirst ? I : std::prev(I);
  if (Adjust(Amount, freeRegisters(MBB, I)))
    return;
  // There are too few. Remove what is there already, and take small steps.
  MBB.erase(IsFirst ? MBB.begin() : std::next(Before), I);
  int64_t Sign = Amount < 0 ? -1 : 1;
  int64_t Rest = Sign * Amount;
  // After a call that pushed something, the first step of the prologue aligns SP,
  // and the last step of the epilogue undoes this. In between, SP stays aligned.
  int64_t Unaligned = Rest % StackAlignment;
  Rest -= Unaligned;
  auto IsAligning = [&] {
    return Unaligned == 0 || Adjust(Sign * Unaligned, {});
  };
  bool Fits = Sign > 0 || IsAligning();
  for (int64_t Step = PowerOf2Ceil(Rest); Step >= StackAlignment; Step /= 2)
    while (Rest >= Step && Adjust(Sign * Step, {}))
      Rest -= Step;
  if (!Fits || Rest != 0 || (Sign > 0 && !IsAligning()))
    internalError("no rule can move the stack pointer without another register",
                  MBB.getParent()->getName());
}

void copyRegister(MachineBasicBlock &MBB, MachineBasicBlock::iterator I,
                  const DebugLoc &DL, Register From, Register To,
                  const Origin &Why, uint32_t Flags = 0,
                  bool IsExpanding = false) {
  const MachineFunction &MF = *MBB.getParent();
  const TargetRegisterInfo &TRI = *MF.getSubtarget().getRegisterInfo();
  RuleSelector Selector(MBB, I, DL, Flags);
  Selector.useOnly({});
  Selector.setOrigin(Why);
  if (IsExpanding)
    Selector.useAfterExpansion(LiveRegUnits(TRI));
  if (Selector.select(Selector.value(From), To))
    return;
  internalError(Twine("no rule can copy ") + TRI.getName(From) + " to " +
                    TRI.getName(To) + " without another register",
                MF.getName());
}

/// A pseudo-instruction that uses the stack frame.
struct FrameAccess {
  RuleOp Op;
  /// 1 for an address.
  unsigned Bytes;
};

std::optional<FrameAccess> frameAccessOf(unsigned Opcode) {
  switch (Opcode) {
  case P_FRAME_ADDR:
    return {{RuleOp::Add, 1}};
  case P_FRAME_LOAD8U:
    return {{RuleOp::Load8u, 1}};
  case P_FRAME_LOAD8S:
    return {{RuleOp::Load8s, 1}};
  case P_FRAME_LOAD16U:
    return {{RuleOp::Load16u, 2}};
  case P_FRAME_LOAD16S:
    return {{RuleOp::Load16s, 2}};
  case P_FRAME_LOAD32:
    return {{RuleOp::Load32, 4}};
  case P_FRAME_STORE8:
    return {{RuleOp::Store8, 1}};
  case P_FRAME_STORE16:
    return {{RuleOp::Store16, 2}};
  case P_FRAME_STORE32:
    return {{RuleOp::Store32, 4}};
  default:
    return std::nullopt;
  }
}

/// The access at an offset from a register, and where its result goes.
std::pair<RuleSelector::Node, Register>
frameAccess(RuleSelector &Selector, RuleOp Op, Register Reg, Register Base,
            int64_t Offset, ArrayRef<MachineMemOperand *> Memory = {}) {
  RuleSelector::Node Address = addConstant(Selector, Base, Offset);
  if (Op == RuleOp::Add)
    return {Address, Reg};
  if (is_contained({RuleOp::Store8, RuleOp::Store16, RuleOp::Store32}, Op))
    return {Selector.operation(Op, {Address, Selector.value(Reg)}, Memory),
            Register()};
  return {Selector.operation(Op, {Address}, Memory), Reg};
}

bool fits(RuleSelector &Selector, RuleOp Op, Register Reg, Register Base,
          int64_t Offset) {
  auto [Access, Result] = frameAccess(Selector, Op, Reg, Base, Offset);
  return Selector.fits(Access, Result);
}

/// The slots for saving registers late are right above the arguments of calls.
/// No rule could access one without another register. Reports an error if a rule
/// could without these arguments. Returns false if there is another reason, which
/// is a mistake in this compiler or its rules.
bool reportManyArguments(RuleSelector &Selector, const MachineFunction &MF,
                         RuleOp Op, Register Reg, Register Base,
                         int64_t Offset) {
  int64_t Arguments = MF.getFrameInfo().getMaxCallFrameSize();
  if (Base != Register(StackPointer) ||
      !fits(Selector, Op, Reg, Base, Offset - Arguments))
    return false;
  reportUnsupported(MF.getFunction(),
                    "a call has too many arguments on the stack");
  return true;
}

/// Accesses the frame before MI only with the registers that MI names. Returns
/// false if no rule can.
bool accessWithoutRegister(MachineInstr &MI, RuleOp Op, Register Base,
                           int64_t Offset) {
  RuleSelector Selector(*MI.getParent(), MI, MI.getDebugLoc(), MI.getFlags());
  Selector.useOnly({});
  Selector.setOrigin(Origin(Purpose::Spill));
  auto [Node, Result] = frameAccess(Selector, Op, MI.getOperand(0).getReg(),
                                    Base, Offset, MI.memoperands());
  return Selector.select(Node, Result);
}

/// Whether the function has something on the stack, or calls another one.
bool needsFrame(const MachineFrameInfo &MFI) {
  if (MFI.hasCalls() || MFI.adjustsStack())
    return true;
  for (int Index = 0; Index < MFI.getObjectIndexEnd(); ++Index)
    if (!MFI.isDeadObjectIndex(Index))
      return true;
  return false;
}

/// Makes the frame larger if a hidden option for tests says so. The last object
/// is the closest to SP, so all others move away from it.
void addTestBytes(MachineFrameInfo &MFI) {
  if (unsigned Bytes = testConditions().FrameBytes; Bytes && needsFrame(MFI))
    MFI.CreateStackObject(Bytes, Align(1), /*isSpillSlot=*/false);
}

/// How far the prologue moves SP before it saves registers, and the epilogue
/// after it restores them. That is the whole frame if no rule then needs another
/// register. Otherwise it is just enough for the saved registers.
int64_t outerSize(MachineFunction &MF) {
  const MachineFrameInfo &MFI = MF.getFrameInfo();
  int64_t Size = MFI.getStackSize();
  RuleSelector Selector(MF.front(), MF.front().end(), DebugLoc());
  auto CanAdjust = [&](int64_t Amount) {
    return Selector.fits(addConstant(Selector, StackPointer, Amount),
                         StackPointer);
  };
  // Stands for any register that instructions can name.
  Register Any = Register::index2VirtReg(0);
  bool Fits = CanAdjust(-Size) && CanAdjust(Size);
  int64_t Needed = 0;
  for (const CalleeSavedInfo &Info : MFI.getCalleeSavedInfo()) {
    int64_t Offset = MFI.getObjectOffset(Info.getFrameIdx()) + PushedBytes;
    Needed = std::max(Needed, -Offset);
    for (RuleOp Op : {RuleOp::Load32, RuleOp::Store32})
      Fits &= fits(Selector, Op, Any, StackPointer, Size + Offset);
  }
  // SP must be aligned in between, too. It was before the call pushed anything.
  return Fits || Needed == 0
             ? Size
             : alignTo(Needed + PushedBytes, StackAlignment) - PushedBytes;
}

/// Whether an access to the frame can need a register besides its own.
bool mayNeedScavenger(const MachineFunction &MF, MachineBasicBlock &MBB) {
  const MachineFrameInfo &MFI = MF.getFrameInfo();
  Register Base = MFI.hasVarSizedObjects() ? FramePointer : StackPointer;
  // The scavenger's own slots and their alignment come on top.
  int64_t Size = MFI.estimateStackSize(MF) + 64;
  int64_t End = Size;
  for (int Index = MFI.getObjectIndexBegin(); Index < 0; ++Index)
    End = std::max(End, Size + PushedBytes + MFI.getObjectOffset(Index) +
                            MFI.getObjectSize(Index));
  RuleSelector Selector(MBB, MBB.end(), DebugLoc());
  DenseSet<std::pair<unsigned, Register>> Seen;
  for (const MachineBasicBlock &Block : MF) {
    for (const MachineInstr &MI : Block) {
      std::optional<FrameAccess> Access = frameAccessOf(MI.getOpcode());
      // Saving registers needs no slots.
      if (!Access || MFI.isCalleeSavedObjectIndex(MI.getOperand(1).getIndex()))
        continue;
      // A few more bytes do not matter to a large frame.
      if (End > 1024)
        return true;
      Register Reg = MI.getOperand(0).getReg();
      if (!Seen.insert({MI.getOpcode(), Reg}).second)
        continue;
      for (int64_t Offset = 0; Offset < End; Offset += Access->Bytes)
        if (!fits(Selector, Access->Op, Reg, Base, Offset))
          return true;
    }
  }
  return false;
}

Register accessedSlot(const MachineInstr &MI, unsigned Opcode,
                      int &FrameIndex) {
  if (MI.getOpcode() != Opcode || !MI.getOperand(1).isFI() ||
      MI.getOperand(2).getImm() != 0)
    return Register();
  FrameIndex = MI.getOperand(1).getIndex();
  return MI.getOperand(0).getReg();
}

/// Completes a load or store of a whole stack slot.
void addSlot(const MachineInstrBuilder &MI, int FrameIndex,
             MachineMemOperand::Flags Access, MachineInstr::MIFlag Flags) {
  MachineFunction &MF = *MI->getMF();
  const MachineFrameInfo &MFI = MF.getFrameInfo();
  MI.addFrameIndex(FrameIndex)
      .addImm(0)
      .addMemOperand(MF.getMachineMemOperand(
          MachinePointerInfo::getFixedStack(MF, FrameIndex), Access,
          MFI.getObjectSize(FrameIndex), MFI.getObjectAlign(FrameIndex)))
      .setMIFlags(Flags);
}

} // namespace

LiveRegUnits llvm::@ID@::liveRegisters(MachineBasicBlock &MBB,
                                          MachineBasicBlock::iterator I) {
  LiveRegUnits Live(*MBB.getParent()->getSubtarget().getRegisterInfo());
  Live.addLiveOuts(MBB);
  for (const MachineInstr &MI : reverse(make_range(I, MBB.end())))
    Live.stepBackward(MI);
  return Live;
}

SmallVector<Register, 32>
llvm::@ID@::freeRegisters(MachineBasicBlock &MBB,
                             MachineBasicBlock::iterator I) {
  const MachineFunction &MF = *MBB.getParent();
  LiveRegUnits Live = liveRegisters(MBB, I);
  SmallVector<Register, 32> Free;
  for (MCPhysReg Reg : valueRegisters(MF))
    if (Live.available(Reg))
      Free.push_back(Reg);
  return Free;
}

bool @ID@FrameLowering::hasFPImpl(const MachineFunction &MF) const {
  return MF.getFrameInfo().hasVarSizedObjects() ||
         MF.getTarget().Options.DisableFramePointerElim(MF);
}

bool @ID@FrameLowering::hasReservedCallFrame(const MachineFunction &MF) const {
  return !MF.getFrameInfo().hasVarSizedObjects();
}

void @ID@FrameLowering::determineCalleeSaves(MachineFunction &MF,
                                             BitVector &SavedRegs,
                                             RegScavenger *RS) const {
  TargetFrameLowering::determineCalleeSaves(MF, SavedRegs, RS);
  if (hasFP(MF))
    SavedRegs.set(FramePointer);
}

void @ID@FrameLowering::processFunctionBeforeFrameFinalized(
    MachineFunction &MF, RegScavenger *RS) const {
  MachineFrameInfo &MFI = MF.getFrameInfo();
  // The code that lowers a variable-size object aligns its address itself.
  for (int Index = 0; Index < MFI.getObjectIndexEnd(); ++Index)
    if (!MFI.isDeadObjectIndex(Index) &&
        !MFI.isVariableSizedObjectIndex(Index) &&
        MFI.getObjectAlign(Index) > getStackAlign())
      reportUnsupported(
          MF.getFunction(),
          "a stack object needs more alignment than the stack has");

  // Rules that pass a value in flags are still pseudo-instructions, which say
  // that they change flags and not that they read them. The code that LLVM
  // inserts until it expands them relies on this. It does not keep flags.
  const TargetRegisterInfo &TRI = *STI.getRegisterInfo();
  for (const MachineBasicBlock &MBB : MF)
    for (const MachineInstr &MI : MBB)
      for (const MachineOperand &Operand : MI.operands())
        if (Operand.isReg() && Operand.readsReg() &&
            RuleSelector::changes(Operand.getReg()))
          internalError(Twine("an instruction reads ") +
                            TRI.getName(Operand.getReg()) +
                            ", which other instructions can change before",
                        MF.getName());

  addTestBytes(MFI);
  // The addresses that need no other register are those close to SP, where the
  // last objects are.
  int64_t Size = 0;
  for (const MachineBasicBlock &MBB : MF)
    Size += MBB.size() * MaxExpandedSize + MBB.getAlignment().value();
  if (!STI.getInstrInfo()->isBranchOffsetInRange(JUMP, alignTo(Size, 16)))
    for (int I = 0; I < 2; ++I)
      MF.getInfo<@ID@MachineFunctionInfo>()->JumpSlots.push_back(
          MFI.CreateSpillStackObject(4, Align(4)));

  // With all registers in use, each new value takes one from the program. The
  // work list refuses rules that need more of them at the same time.
  if (mayNeedScavenger(MF, MF.front()))
    for (unsigned I = 0; I < MaxFrameValues; ++I)
      RS->addScavengingFrameIndex(MFI.CreateSpillStackObject(4, Align(4)));

  // From here on, eliminateFrameIndex may make virtual registers. LLVM's
  // scavenger replaces them at the end of this pass and sets this again.
  MF.getProperties().resetNoVRegs();
}

StackOffset
@ID@FrameLowering::getFrameIndexReference(const MachineFunction &MF, int FI,
                                          Register &FrameReg) const {
  const MachineFrameInfo &MFI = MF.getFrameInfo();
  FrameReg = MFI.hasVarSizedObjects() ? FramePointer : StackPointer;
  return StackOffset::getFixed(MFI.getObjectOffset(FI) + MFI.getStackSize() +
                               PushedBytes);
}

void @ID@FrameLowering::emitPrologue(MachineFunction &MF,
                                     MachineBasicBlock &MBB) const {
  MachineFrameInfo &MFI = MF.getFrameInfo();
  // The rest that LLVM adds to the bytes that a call pushed is of no use here.
  if (!needsFrame(MFI))
    MFI.setStackSize(0);
  int64_t Outer = outerSize(MF);
  MachineBasicBlock::iterator I = MBB.begin();
  DebugLoc DL;
  adjustStack(MBB, I, DL, -Outer, MachineInstr::FrameSetup);
  // LLVM has inserted one instruction for each saved register.
  std::advance(I, MFI.getCalleeSavedInfo().size());
  adjustStack(MBB, I, DL, Outer - int64_t(MFI.getStackSize()),
              MachineInstr::FrameSetup);
  if (hasFP(MF))
    copyRegister(MBB, I, DL, StackPointer, FramePointer,
                 Origin(Purpose::StackPointer),
                 MachineInstr::FrameSetup);
}

void @ID@FrameLowering::emitEpilogue(MachineFunction &MF,
                                     MachineBasicBlock &MBB) const {
  const MachineFrameInfo &MFI = MF.getFrameInfo();
  const std::vector<CalleeSavedInfo> &Saved = MFI.getCalleeSavedInfo();
  int64_t Outer = outerSize(MF);
  MachineBasicBlock::iterator Return = MBB.getFirstTerminator();
  MachineBasicBlock::iterator Restore = std::prev(Return, Saved.size());
  DebugLoc DL = Return->getDebugLoc();
  // RETURN does not say that it reads the return address.
  for (const CalleeSavedInfo &Info : Saved)
    if (Info.getReg() == ReturnAddressReg)
      Return->addOperand(MF, MachineOperand::CreateReg(ReturnAddressReg,
                                                       /*isDef=*/false,
                                                       /*isImp=*/true));
  if (MFI.hasVarSizedObjects())
    copyRegister(MBB, Restore, DL, FramePointer, StackPointer,
                 Origin(Purpose::StackPointer),
                 MachineInstr::FrameDestroy);
  adjustStack(MBB, Restore, DL, int64_t(MFI.getStackSize()) - Outer,
              MachineInstr::FrameDestroy);
  adjustStack(MBB, Return, DL, Outer, MachineInstr::FrameDestroy);
}

MachineBasicBlock::iterator @ID@FrameLowering::eliminateCallFramePseudoInstr(
    MachineFunction &MF, MachineBasicBlock &MBB,
    MachineBasicBlock::iterator MI) const {
  if (!hasReservedCallFrame(MF)) {
    const TargetInstrInfo &TII = *STI.getInstrInfo();
    int64_t Amount = alignTo(TII.getFrameSize(*MI), getStackAlign());
    adjustStack(MBB, MI, MI->getDebugLoc(),
                TII.isFrameSetup(*MI) ? -Amount : Amount, /*Flags=*/0);
  }
  return MBB.erase(MI);
}

bool @ID@RegisterInfo::eliminateFrameIndex(MachineBasicBlock::iterator II,
                                           int SPAdj, unsigned FIOperandNum,
                                           RegScavenger *RS) const {
  MachineInstr &MI = *II;
  MachineBasicBlock &MBB = *MI.getParent();
  MachineFunction &MF = *MBB.getParent();
  const MachineFrameInfo &MFI = MF.getFrameInfo();
  std::optional<FrameAccess> Access = frameAccessOf(MI.getOpcode());
  if (!Access)
    internalError("an instruction cannot use a stack object", MF.getName());

  int Index = MI.getOperand(FIOperandNum).getIndex();
  Register Base;
  int64_t Offset =
      getFrameLowering(MF)->getFrameIndexReference(MF, Index, Base).getFixed();
  RuleSelector Selector(MBB, II, MI.getDebugLoc(), MI.getFlags());
  if (MFI.isCalleeSavedObjectIndex(Index)) {
    // Only the prologue and epilogue access these, while SP is not yet, or no
    // longer, where it is in between.
    Base = StackPointer;
    Offset += outerSize(MF) - int64_t(MFI.getStackSize());
    Selector.useOnly(freeRegisters(MBB, II));
    Selector.setOrigin(Origin(Purpose::SavedRegister));
  } else if (MFI.isSpillSlotObjectIndex(Index)) {
    Selector.setOrigin(Origin(Purpose::Spill));
  } else {
    Selector.setOrigin(Origin::of(MI));
  }
  Offset += MI.getOperand(FIOperandNum + 1).getImm();
  // LLVM's scavenger uses its slots because no register is free. If this needed
  // one, LLVM would look for it in a second pass, which does not know that the
  // slots are in use. It could overwrite them without an error.
  if (RS && RS->isScavengingFrameIndex(Index)) {
    if (accessWithoutRegister(MI, Access->Op, Base, Offset)) {
      MI.eraseFromParent();
      return true;
    }
    if (!reportManyArguments(Selector, MF, Access->Op,
                             MI.getOperand(0).getReg(), Base, Offset))
      internalError("no rule can save a register without another one",
                    MF.getName());
    // LLVM would stop at another virtual register. Nobody sees this code.
    Selector.useOnly(to_vector_of<Register>(GPRRegClass));
  }
  auto [Node, Result] =
      frameAccess(Selector, Access->Op, MI.getOperand(0).getReg(), Base, Offset,
                  MI.memoperands());
  if (!Selector.selectWithFew(Node, Result))
    internalError("no rule can access a stack object with the free registers",
                  MF.getName());
  MI.eraseFromParent();
  return true;
}

void @ID@InstrInfo::copyPhysReg(MachineBasicBlock &MBB,
                                MachineBasicBlock::iterator MBBI,
                                const DebugLoc &DL, Register DstReg,
                                Register SrcReg, bool KillSrc,
                                bool RenamableDest, bool RenamableSrc) const {
  // LLVM calls this while it expands pseudo-instructions, and does not look at
  // what this inserts. No flag is in use between two of them, and a proved rule
  // changes no other register besides its result.
  Origin Why;
  if (MBBI != MBB.end() && MBBI->isCopy() &&
      MBBI->getOperand(0).getReg() == DstReg &&
      MBBI->getOperand(1).getReg() == SrcReg)
    Why = Origin::of(*MBBI);
  copyRegister(MBB, MBBI, DL, SrcReg, DstReg, Why, /*Flags=*/0,
               /*IsExpanding=*/true);
}

void @ID@InstrInfo::storeRegToStackSlot(MachineBasicBlock &MBB,
                                        MachineBasicBlock::iterator MBBI,
                                        Register SrcReg, bool IsKill,
                                        int FrameIndex,
                                        const TargetRegisterClass *RC,
                                        Register VReg,
                                        MachineInstr::MIFlag Flags) const {
  addSlot(BuildMI(MBB, MBBI, DebugLoc(), get(P_FRAME_STORE32))
              .addReg(SrcReg, getKillRegState(IsKill)),
          FrameIndex, MachineMemOperand::MOStore, Flags);
}

void @ID@InstrInfo::loadRegFromStackSlot(MachineBasicBlock &MBB,
                                         MachineBasicBlock::iterator MBBI,
                                         Register DstReg, int FrameIndex,
                                         const TargetRegisterClass *RC,
                                         Register VReg, unsigned SubReg,
                                         MachineInstr::MIFlag Flags) const {
  addSlot(BuildMI(MBB, MBBI, DebugLoc(), get(P_FRAME_LOAD32), DstReg),
          FrameIndex, MachineMemOperand::MOLoad, Flags);
}

Register @ID@InstrInfo::isLoadFromStackSlot(const MachineInstr &MI,
                                            int &FrameIndex) const {
  return accessedSlot(MI, P_FRAME_LOAD32, FrameIndex);
}

Register @ID@InstrInfo::isStoreToStackSlot(const MachineInstr &MI,
                                           int &FrameIndex) const {
  return accessedSlot(MI, P_FRAME_STORE32, FrameIndex);
}

bool @ID@FrameLowering::accessSlot(MachineBasicBlock &MBB, const DebugLoc &DL,
                                   RuleOp Op, Register Reg,
                                   int FrameIndex,
                                   const std::optional<LiveRegUnits> &InUse)
    const {
  MachineFunction &MF = *MBB.getParent();
  Register Base;
  int64_t Offset = getFrameIndexReference(MF, FrameIndex, Base).getFixed();
  RuleSelector Selector(MBB, MBB.end(), DL);
  Selector.useOnly({});
  Selector.useAfterExpansion(InUse);
  Origin Why(Purpose::LongJump);
  Why.add(Purpose::Spill);
  Selector.setOrigin(Why);
  auto [Node, Result] = frameAccess(Selector, Op, Reg, Base, Offset);
  if (Selector.select(Node, Result))
    return true;
  if (!reportManyArguments(Selector, MF, Op, Reg, Base, Offset))
    internalError("a long jump needs a register, but no rule can save one "
                  "without changing others",
                  MF.getName());
  return false;
}
