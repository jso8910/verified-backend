#include "CallLowering.h"
#include "ABI.h"
#include "Idioms.h"
#include "MCTargetDesc/InternalError.h"
#include "MachineFunctionInfo.h"
#include "Rules.h"
#include "Subtarget.h"
#include "TargetLowering.h"
#include "Unsupported.h"
#include "llvm/CodeGen/CallingConvLower.h"
#include "llvm/CodeGen/FunctionLoweringInfo.h"
#include "llvm/CodeGen/GlobalISel/MachineIRBuilder.h"
#include "llvm/CodeGen/GlobalISel/Utils.h"
#include "llvm/CodeGen/MachineFrameInfo.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/IR/DataLayout.h"
#include "llvm/IR/Function.h"
#include "llvm/Support/Alignment.h"
#include "llvm/Target/TargetMachine.h"
#include <algorithm>

using namespace llvm;
using namespace llvm::@ID@;

/// A call instruction that reaches at least this far is good enough, unless
/// the code model is `large`. LLD reports calls that do not reach.
static constexpr int64_t UsualProgramSize = 1 << 19;

namespace {

const LLT Pointer = LLT::pointer(0, 32);
const LLT Word = LLT::scalar(32);

/// Whether `F` can pass or get a value of this type.
bool isSupported(Type *Ty, const Function &F) {
  if (Ty->isVectorTy()) {
    reportUnsupported(F, "passing vectors to functions is not supported yet");
    return false;
  }
  if (Ty->isAggregateType())
    return all_of(Ty->subtypes(),
                  [&](Type *Part) { return isSupported(Part, F); });
  return Ty->isIntegerTy() || Ty->isPointerTy() || Ty->isFloatTy() ||
         Ty->isDoubleTy() || Ty->isFP128Ty();
}

/// Gives the words of each argument the places that `Abi::assign` in the
/// isa-abi crate does, except that nothing goes by pointer any more.
struct ArgumentAssigner : CallLowering::ValueAssigner {
  // LLVM does not use the first argument for anything else than assignArg.
  ArgumentAssigner() : ValueAssigner(/*IsIncoming=*/false, nullptr) {}

  /// Finds places for all words of an argument.
  void place(unsigned Count, Align Alignment, bool IsVariadic, CCState &State) {
    Alignment = std::clamp(Alignment, Align(4), Align(MaxStackArgAlignment));
    if (!IsVariadic || !VariadicOnStack) {
      unsigned Next = State.getFirstUnallocated(ArgRegs);
      bool NeedsEven = EvenRegister == EvenRegisterKind::Always ||
                       (EvenRegister == EvenRegisterKind::VariadicOnly &&
                        IsVariadic);
      if (NeedsEven && Alignment > 4 && Next % 2 != 0) {
        State.AllocateReg(ArgRegs);
        Next = State.getFirstUnallocated(ArgRegs);
      }
      if (SplitArguments || Count <= ArgRegs.size() - Next) {
        for (; Count > 0 && Next < ArgRegs.size(); --Count, ++Next)
          Places.push_back({State.AllocateReg(ArgRegs), 0});
      } else {
        // Later arguments follow this one on the stack.
        while (State.AllocateReg(ArgRegs)) {
        }
      }
    }
    if (Count == 0)
      return;
    int64_t Offset = State.AllocateStack(4 * Count, Alignment);
    for (unsigned I = 0; I < Count; ++I)
      Places.push_back({MCRegister(), Offset + 4 * I});
  }

  /// Called for each word in the same order.
  bool assignArg(unsigned ValNo, EVT OrigVT, MVT ValVT, MVT LocVT,
                 CCValAssign::LocInfo LocInfo,
                 const CallLowering::ArgInfo &Info, ISD::ArgFlagsTy Flags,
                 CCState &State) override {
    auto [Reg, Offset] = Places[Next++];
    State.addLoc(
        Reg ? CCValAssign::getReg(ValNo, ValVT, Reg, LocVT, LocInfo)
            : CCValAssign::getMem(ValNo, ValVT, Offset, LocVT, LocInfo));
    return false;
  }

private:
  /// A register, or none and an offset in the stack arguments.
  SmallVector<std::pair<MCRegister, int64_t>, 16> Places;
  unsigned Next = 0;
};

bool assignResult(unsigned ValNo, MVT ValVT, MVT LocVT,
                  CCValAssign::LocInfo LocInfo, ISD::ArgFlagsTy Flags,
                  Type *OrigTy, CCState &State) {
  MCRegister Reg = State.AllocateReg(RetRegs);
  if (!Reg || LocVT != MVT::i32)
    return true;
  State.addLoc(CCValAssign::getReg(ValNo, ValVT, Reg, LocVT, LocInfo));
  return false;
}

/// Puts arguments or results where User, a call or return, expects them.
struct OutgoingHandler : CallLowering::OutgoingValueHandler {
  OutgoingHandler(MachineIRBuilder &Builder, MachineInstrBuilder User)
      : OutgoingValueHandler(Builder, *Builder.getMRI()), User(User) {}

  Register getStackAddress(uint64_t Size, int64_t Offset,
                           MachinePointerInfo &Info,
                           ISD::ArgFlagsTy Flags) override {
    if (!SP)
      SP = MIRBuilder.buildCopy(Pointer, Register(StackPointer)).getReg(0);
    Info = MachinePointerInfo::getStack(MIRBuilder.getMF(), Offset);
    if (Offset == 0)
      return SP;
    auto Distance = MIRBuilder.buildConstant(Word, Offset);
    return MIRBuilder.buildPtrAdd(Pointer, SP, Distance).getReg(0);
  }

  void assignValueToAddress(Register Value, Register Address, LLT Ty,
                            const MachinePointerInfo &Info,
                            const CCValAssign &VA) override {
    Align Alignment =
        commonAlignment(Align(StackAlignment), VA.getLocMemOffset());
    MIRBuilder.buildStore(extendRegister(Value, VA), Address, Info, Alignment);
  }

  void assignValueToReg(Register Value, Register Reg, const CCValAssign &VA,
                        ISD::ArgFlagsTy Flags) override {
    MIRBuilder.buildCopy(Reg, extendRegister(Value, VA));
    User.addUse(Reg, RegState::Implicit);
  }

private:
  MachineInstrBuilder User;
  /// The stack pointer, if an argument has needed it.
  Register SP;
};

/// Takes a function's arguments, or the results of Call.
struct IncomingHandler : CallLowering::IncomingValueHandler {
  explicit IncomingHandler(MachineIRBuilder &Builder,
                           MachineInstr *Call = nullptr)
      : IncomingValueHandler(Builder, *Builder.getMRI()), Call(Call) {}

  Register getStackAddress(uint64_t Size, int64_t Offset,
                           MachinePointerInfo &Info,
                           ISD::ArgFlagsTy Flags) override {
    MachineFunction &MF = MIRBuilder.getMF();
    int Index = MF.getFrameInfo().CreateFixedObject(Size, Offset,
                                                    /*IsImmutable=*/true);
    Info = MachinePointerInfo::getFixedStack(MF, Index);
    return MIRBuilder.buildFrameIndex(Pointer, Index).getReg(0);
  }

  void assignValueToAddress(Register Value, Register Address, LLT Ty,
                            const MachinePointerInfo &Info,
                            const CCValAssign &VA) override {
    MIRBuilder.buildLoad(Value, Address, Info,
                         inferAlignFromPtrInfo(MIRBuilder.getMF(), Info));
  }

  void assignValueToReg(Register Value, Register Reg, const CCValAssign &VA,
                        ISD::ArgFlagsTy Flags) override {
    if (Call)
      Call->addOperand(MachineOperand::CreateReg(Reg, /*isDef=*/true,
                                                 /*isImp=*/true));
    else
      MIRBuilder.getMBB().addLiveIn(Reg.asMCReg());
    IncomingValueHandler::assignValueToReg(Value, Reg, VA, Flags);
  }

private:
  MachineInstr *Call;
};

/// Stores the registers that can have variadic arguments below those on the
/// stack, so that all are in a row.
void saveVariadicRegisters(MachineIRBuilder &Builder, CCState &State) {
  MachineFunction &MF = Builder.getMF();
  MachineFrameInfo &MFI = MF.getFrameInfo();
  ArrayRef<MCPhysReg> Free;
  if (!VariadicOnStack)
    Free = ArgRegs.drop_front(State.getFirstUnallocated(ArgRegs));
  auto CreateObject = [&](int64_t Offset) {
    return MFI.CreateFixedObject(4, Offset, /*IsImmutable=*/false,
                                 /*isAliased=*/true);
  };
  int64_t Offset = -4 * int64_t(Free.size());
  int First = CreateObject(Free.empty() ? State.getStackSize() : Offset);
  MF.getInfo<@ID@MachineFunctionInfo>()->VariadicArguments = First;
  for (MCPhysReg Reg : Free) {
    int Index = Reg == Free.front() ? First : CreateObject(Offset);
    Offset += 4;
    Builder.getMBB().addLiveIn(Reg);
    auto Value = Builder.buildCopy(Word, Register(Reg));
    Builder.buildStore(Value, Builder.buildFrameIndex(Pointer, Index),
                       MachinePointerInfo::getFixedStack(MF, Index), Align(4));
  }
}

} // namespace

@ID@CallLowering::@ID@CallLowering(const @ID@TargetLowering &TLI)
    : CallLowering(&TLI) {}

bool @ID@CallLowering::canLowerReturn(MachineFunction &MF, CallingConv::ID CC,
                                      SmallVectorImpl<BaseArgInfo> &Outs,
                                      bool IsVarArg) const {
  SmallVector<CCValAssign, 4> Locations;
  CCState State(CC, IsVarArg, MF, Locations, MF.getFunction().getContext());
  return checkReturn(State, Outs, assignResult);
}

bool @ID@CallLowering::lowerReturn(MachineIRBuilder &MIRBuilder,
                                   const Value *Val, ArrayRef<Register> VRegs,
                                   FunctionLoweringInfo &FLI) const {
  MachineFunction &MF = MIRBuilder.getMF();
  const Function &F = MF.getFunction();
  const DataLayout &DL = MF.getDataLayout();
  MachineInstrBuilder Return = MIRBuilder.buildInstrNoInsert(RETURN);
  OutgoingHandler Handler(MIRBuilder, Return);

  Register Address = MF.getInfo<@ID@MachineFunctionInfo>()->ResultAddress;
  if (!FLI.CanLowerReturn) {
    Address = FLI.DemoteRegister;
    insertSRetStores(MIRBuilder, Val->getType(), VRegs, Address);
  } else if (!VRegs.empty()) {
    if (!isSupported(Val->getType(), F))
      return false;
    ArgInfo Result(VRegs, Val->getType(), 0);
    setArgFlags(Result, AttributeList::ReturnIndex, DL, F);
    SmallVector<ArgInfo, 4> Parts;
    splitToValueTypes(Result, Parts, DL, F.getCallingConv());
    OutgoingValueAssigner Assigner(assignResult);
    if (!determineAndHandleAssignments(Handler, Assigner, Parts, MIRBuilder,
                                       F.getCallingConv(), F.isVarArg()))
      return false;
  }
  if (ReturnsResultAddress && Address) {
    MIRBuilder.buildCopy(Register(RetRegs[0]), Address);
    Return.addUse(RetRegs[0], RegState::Implicit);
  }
  MIRBuilder.insertInstr(Return);
  return true;
}

bool @ID@CallLowering::assignArguments(ArrayRef<ArgInfo> Arguments,
                                       SmallVectorImpl<ArgInfo> &Parts,
                                       CCState &State) const {
  const Function &F = State.getMachineFunction().getFunction();
  CallingConv::ID CC = State.getCallingConv();
  if (CC != CallingConv::C && CC != CallingConv::Fast) {
    reportUnsupported(F, "this calling convention is not supported");
    return false;
  }
  const DataLayout &DL = F.getDataLayout();
  ArgumentAssigner Assigner;
  for (const ArgInfo &Argument : Arguments) {
    if (Argument.Flags[0].isByVal()) {
      reportUnsupported(F, "byval arguments are not supported");
      return false;
    }
    if (!isSupported(Argument.Ty, F))
      return false;
    size_t First = Parts.size();
    splitToValueTypes(Argument, Parts, DL, State.getCallingConv());
    unsigned Words = 0;
    for (const ArgInfo &Part : drop_begin(Parts, First))
      Words += divideCeil(DL.getTypeSizeInBits(Part.Ty), 32);
    Assigner.place(Words, DL.getABITypeAlign(Argument.Ty),
                   Argument.Flags[0].isVarArg(), State);
  }
  return determineAssignments(Assigner, Parts, State);
}

bool @ID@CallLowering::lowerFormalArguments(MachineIRBuilder &MIRBuilder,
                                            const Function &F,
                                            ArrayRef<ArrayRef<Register>> VRegs,
                                            FunctionLoweringInfo &FLI) const {
  MachineFunction &MF = MIRBuilder.getMF();
  const DataLayout &DL = MF.getDataLayout();
  SmallVector<ArgInfo, 8> Arguments;
  if (!FLI.CanLowerReturn)
    insertSRetIncomingArgument(F, Arguments, FLI.DemoteRegister,
                               MF.getRegInfo(), DL);
  for (auto [Argument, Registers] : zip_equal(F.args(), VRegs)) {
    if (Argument.getType()->isEmptyTy())
      continue;
    unsigned Index = Argument.getArgNo();
    ArgInfo Info(Registers, Argument, Index);
    setArgFlags(Info, Index + AttributeList::FirstArgIndex, DL, F);
    if (Argument.hasStructRetAttr())
      MF.getInfo<@ID@MachineFunctionInfo>()->ResultAddress = Registers[0];
    Arguments.push_back(std::move(Info));
  }

  SmallVector<ArgInfo, 16> Parts;
  SmallVector<CCValAssign, 16> Locations;
  CCState State(F.getCallingConv(), F.isVarArg(), MF, Locations,
                F.getContext());
  IncomingHandler Handler(MIRBuilder);
  if (!assignArguments(Arguments, Parts, State) ||
      !handleAssignments(Handler, Parts, State, Locations, MIRBuilder))
    return false;
  if (F.isVarArg())
    saveVariadicRegisters(MIRBuilder, State);
  return true;
}

bool @ID@CallLowering::lowerCall(MachineIRBuilder &MIRBuilder,
                                 CallLoweringInfo &Info) const {
  MachineFunction &MF = MIRBuilder.getMF();
  if (Info.IsMustTailCall) {
    reportUnsupported(MF.getFunction(), "musttail calls are not supported",
                      MIRBuilder.getDL());
    return false;
  }
  const auto &STI = MF.getSubtarget<@ID@Subtarget>();
  const TargetRegisterInfo &TRI = *STI.getRegisterInfo();
  const TargetInstrInfo &TII = *STI.getInstrInfo();
  bool IsNear = MF.getTarget().getCodeModel() != CodeModel::Large &&
                TII.isBranchOffsetInRange(CALL, UsualProgramSize);
  if (!Info.Callee.isReg() && !IsNear && !idiomOf(CALL_REGISTER).empty()) {
    Register Address = MF.getRegInfo().createVirtualRegister(&GPRRegClass);
    RuleSelector Selector(MIRBuilder.getMBB(), MIRBuilder.getInsertPt(),
                          MIRBuilder.getDL());
    if (!Selector.select(Selector.target(Info.Callee), Address))
      internalError("no rule loads the address of a function", MF.getName());
    Info.Callee = MachineOperand::CreateReg(Address, /*isDef=*/false);
  }
  unsigned Opcode = Info.Callee.isReg() ? CALL_REGISTER : CALL;
  if (idiomOf(Opcode).empty()) {
    reportUnsupported(MF.getFunction(),
                      "calling the address in a register is not supported",
                      MIRBuilder.getDL());
    return false;
  }

  MachineInstrBuilder Start = MIRBuilder.buildInstr(ADJCALLSTACKDOWN);
  MachineInstrBuilder Call = MIRBuilder.buildInstrNoInsert(Opcode);
  Call.add(Info.Callee);
  Call.addRegMask(TRI.getCallPreservedMask(MF, Info.CallConv));

  SmallVector<ArgInfo, 16> Parts;
  SmallVector<CCValAssign, 16> Locations;
  CCState State(Info.CallConv, Info.IsVarArg, MF, Locations,
                MF.getFunction().getContext());
  OutgoingHandler Arguments(MIRBuilder, Call);
  if (!assignArguments(Info.OrigArgs, Parts, State) ||
      !handleAssignments(Arguments, Parts, State, Locations, MIRBuilder))
    return false;
  MIRBuilder.insertInstr(Call);
  if (Info.Callee.isReg())
    constrainOperandRegClass(MF, TRI, MF.getRegInfo(), *STI.getInstrInfo(),
                             *STI.getRegBankInfo(), *Call, Call->getDesc(),
                             Call->getOperand(0), 0);

  if (Info.CanLowerReturn && !Info.OrigRet.Ty->isVoidTy()) {
    if (!isSupported(Info.OrigRet.Ty, MF.getFunction()))
      return false;
    SmallVector<ArgInfo, 4> Results;
    splitToValueTypes(Info.OrigRet, Results, MF.getDataLayout(), Info.CallConv);
    IncomingValueAssigner Assigner(assignResult);
    IncomingHandler Handler(MIRBuilder, Call);
    if (!determineAndHandleAssignments(Handler, Assigner, Results, MIRBuilder,
                                       Info.CallConv, Info.IsVarArg))
      return false;
  }
  int64_t StackSize = State.getStackSize();
  Start.addImm(StackSize).addImm(0);
  MIRBuilder.buildInstr(ADJCALLSTACKUP).addImm(StackSize).addImm(0);
  if (!Info.CanLowerReturn)
    insertSRetLoads(MIRBuilder, Info.OrigRet.Ty, Info.OrigRet.Regs,
                    Info.DemoteRegister, Info.DemoteStackIndex);
  return true;
}
