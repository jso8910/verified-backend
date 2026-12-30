#include "CallLowering.h"
#include "ABI.h"
#include "Idioms.h"
#include "MachineFunctionInfo.h"
#include "Rules.h"
#include "Subtarget.h"
#include "TargetLowering.h"
#include "llvm/CodeGen/CallingConvLower.h"
#include "llvm/CodeGen/FunctionLoweringInfo.h"
#include "llvm/CodeGen/GlobalISel/MachineIRBuilder.h"
#include "llvm/CodeGen/GlobalISel/Utils.h"
#include "llvm/CodeGen/MachineFrameInfo.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/IR/DataLayout.h"
#include "llvm/IR/Function.h"
#include "llvm/Support/Alignment.h"
#include "llvm/Support/ErrorHandling.h"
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
  if (Ty->isVectorTy())
    reportFatalUsageError(
        "passing vectors to functions is not supported yet, in function " +
        F.getName());
  if (Ty->isAggregateType())
    return all_of(Ty->subtypes(),
                  [&](Type *Part) { return isSupported(Part, F); });
  return Ty->isIntegerTy() || Ty->isPointerTy() || Ty->isFloatTy() ||
         Ty->isDoubleTy() || Ty->isFP128Ty();
}

void checkConvention(CallingConv::ID CC) {
  if (CC != CallingConv::C && CC != CallingConv::Fast)
    reportFatalUsageError("unsupported calling convention");
}

/// Gives the words of each argument the places that `Abi::assign` in the
/// isa-abi crate does, except that nothing goes by pointer any more.
struct ArgumentAssigner : CallLowering::ValueAssigner {
  // LLVM does not use the first argument for anything else than assignArg.
  ArgumentAssigner() : ValueAssigner(/*IsIncoming=*/false, nullptr) {}

  /// Finds places for all words of an argument.
  void place(unsigned Count, Align Alignment, bool IsVariadic, CCState &State) {
    auto [InRegisters, Offset] =
        placeRegisters(Count, Alignment, IsVariadic, State);
    for (unsigned I = 0; I < Count - InRegisters; ++I)
      Places.push_back({MCRegister(), Offset + 4 * I});
  }

  /// Does the same, but gives assignArg only the places in registers. Returns
  /// how many they are, and the offset of the other words on the stack.
  std::pair<unsigned, int64_t> placeRegisters(unsigned Count, Align Alignment,
                                              bool IsVariadic,
                                              CCState &State) {
    size_t First = Places.size();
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
    int64_t Offset = Count ? State.AllocateStack(4 * Count, Alignment) : 0;
    return {Places.size() - First, Offset};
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

Register addOffset(MachineIRBuilder &Builder, Register Address,
                   int64_t Offset) {
  if (Offset == 0)
    return Address;
  auto Distance = Builder.buildConstant(Word, Offset);
  return Builder.buildPtrAdd(Pointer, Address, Distance).getReg(0);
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
    return addOffset(MIRBuilder, SP, Offset);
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
                                       SmallVectorImpl<Structure> &Structures,
                                       CCState &State) const {
  checkConvention(State.getCallingConv());
  MachineFunction &MF = State.getMachineFunction();
  const DataLayout &DL = MF.getDataLayout();
  ArgumentAssigner Assigner;
  for (const ArgInfo &Argument : Arguments) {
    ISD::ArgFlagsTy Flags = Argument.Flags[0];
    if (Flags.isByVal()) {
      Structure &S = Structures.emplace_back();
      S.Address = Argument.Regs[0];
      S.Source = Argument.OrigValue;
      S.Size = Flags.getByValSize();
      S.Alignment = Flags.getNonZeroByValAlign();
      auto [InRegisters, Offset] = Assigner.placeRegisters(
          divideCeil(S.Size, 4), S.Alignment, Flags.isVarArg(), State);
      S.Offset = Offset;
      Type *WordType = Type::getInt32Ty(MF.getFunction().getContext());
      for (unsigned I = 0; I < InRegisters; ++I) {
        S.Words.push_back(MF.getRegInfo().createGenericVirtualRegister(Word));
        Parts.emplace_back(S.Words.back(), WordType, Argument.OrigArgIndex);
      }
      continue;
    }
    if (!isSupported(Argument.Ty, MF.getFunction()))
      return false;
    size_t First = Parts.size();
    splitToValueTypes(Argument, Parts, DL, State.getCallingConv());
    unsigned Words = 0;
    for (const ArgInfo &Part : drop_begin(Parts, First))
      Words += divideCeil(DL.getTypeSizeInBits(Part.Ty), 32);
    Assigner.place(Words, DL.getABITypeAlign(Argument.Ty),
                   Flags.isVarArg(), State);
  }
  return determineAssignments(Assigner, Parts, State);
}

void @ID@CallLowering::takeStructure(MachineIRBuilder &Builder,
                                     const Structure &S) const {
  MachineFunction &MF = Builder.getMF();
  MachineFrameInfo &MFI = MF.getFrameInfo();
  int64_t InRegisters = S.bytesInRegisters();
  // The callee may change its copy, also through other pointers.
  auto CreateFixed = [&](uint64_t Size, int64_t Offset) {
    return MFI.CreateFixedObject(Size, Offset, /*IsImmutable=*/false,
                                 /*isAliased=*/true);
  };
  // If some words are in registers and others are not, the others are the first
  // arguments on the stack. The registers are stored right below them, like
  // those of variadic arguments, unless the call pushes something in between or
  // the address would not be aligned.
  assert((!InRegisters || !S.isOnStack() || S.Offset == 0) &&
         "other arguments are between the two parts of a structure");
  int64_t Start = S.Offset - InRegisters;
  bool IsInARow = S.isOnStack() && (!InRegisters || !PushedBytes) &&
                  S.Alignment <= StackAlignment &&
                  Start % int64_t(S.Alignment.value()) == 0;
  int Index = IsInARow
                  ? CreateFixed(S.Size, Start)
                  : MFI.CreateStackObject(alignTo(S.Size, 4), S.Alignment,
                                          /*isSpillSlot=*/false);
  Builder.buildFrameIndex(S.Address, Index);
  for (auto [I, Part] : enumerate(S.Words))
    Builder.buildStore(Part, addOffset(Builder, S.Address, 4 * I),
                       MachinePointerInfo::getFixedStack(MF, Index, 4 * I),
                       commonAlignment(S.Alignment, 4 * I));
  if (IsInARow || !S.isOnStack())
    return;
  uint64_t Rest = S.Size - InRegisters;
  int Source = CreateFixed(Rest, S.Offset);
  auto From = MachinePointerInfo::getFixedStack(MF, Source);
  auto To = MachinePointerInfo::getFixedStack(MF, Index, InRegisters);
  Builder.buildMemCpy(
      addOffset(Builder, S.Address, InRegisters),
      Builder.buildFrameIndex(Pointer, Source),
      Builder.buildConstant(Word, Rest),
      *MF.getMachineMemOperand(To, MachineMemOperand::MOStore, Rest,
                               commonAlignment(S.Alignment, InRegisters)),
      *MF.getMachineMemOperand(From, MachineMemOperand::MOLoad, Rest,
                               inferAlignFromPtrInfo(MF, From)));
}

void @ID@CallLowering::copyToStack(MachineIRBuilder &Builder,
                                   const Structure &S) const {
  MachineFunction &MF = Builder.getMF();
  const TargetLowering &TLI = *getTLI();
  uint64_t InRegisters = S.bytesInRegisters();
  uint64_t Size = S.Size - InRegisters;
  Register SP = Builder.buildCopy(Pointer, Register(StackPointer)).getReg(0);
  Register To = addOffset(Builder, SP, S.Offset);
  Register From = addOffset(Builder, S.Address, InRegisters);
  Register Bytes = Builder.buildConstant(Word, Size).getReg(0);

  // The arguments of memcpy must not need the stack, because the space at the
  // stack pointer already belongs to the other call.
  bool CanCall = ArgRegs.size() >= 3;
  bool OptSize = MF.getFunction().hasOptSize();
  if (!CanCall || divideCeil(Size, 4) <= TLI.getMaxStoresPerMemcpy(OptSize)) {
    Builder.buildInstr(TargetOpcode::G_MEMCPY_INLINE)
        .addUse(To)
        .addUse(From)
        .addUse(Bytes)
        .addMemOperand(MF.getMachineMemOperand(
            MachinePointerInfo::getStack(MF, S.Offset),
            MachineMemOperand::MOStore, Size,
            commonAlignment(Align(StackAlignment), S.Offset)))
        .addMemOperand(MF.getMachineMemOperand(
            MachinePointerInfo(S.Source, InRegisters),
            MachineMemOperand::MOLoad, Size,
            commonAlignment(S.Alignment, InRegisters)));
    return;
  }
  // This call has no ADJCALLSTACKDOWN of its own. It would be inside that of
  // the other call, which LLVM does not allow, and memcpy needs no space.
  RTLIB::LibcallImpl Function = TLI.getLibcallImpl(RTLIB::MEMCPY);
  if (Function == RTLIB::Unsupported)
    reportFatalUsageError("there is no memcpy to pass a large structure");
  StringRef Name = RTLIB::RuntimeLibcallsInfo::getLibcallImplName(Function);
  MachineInstrBuilder Call =
      prepareCall(Builder, MachineOperand::CreateES(Name.data()),
                  TLI.getLibcallImplCallingConv(Function));
  for (auto [Reg, Value] : zip(ArgRegs, ArrayRef({To, From, Bytes}))) {
    Builder.buildCopy(Register(Reg), Value);
    Call.addUse(Reg, RegState::Implicit);
  }
  insertCall(Builder, Call);
}

void @ID@CallLowering::passStructures(MachineIRBuilder &Builder,
                                      ArrayRef<Structure> Structures) const {
  for (const Structure &S : Structures)
    if (S.isOnStack())
      copyToStack(Builder, S);
  // The last word can have up to 3 bytes that are not part of the structure.
  // Clang aligns the address to 4 bytes, so they can be loaded, and nothing
  // uses them.
  for (const Structure &S : Structures)
    for (auto [I, Part] : enumerate(S.Words))
      Builder.buildLoad(Part, addOffset(Builder, S.Address, 4 * I),
                        MachinePointerInfo(S.Source, 4 * I),
                        commonAlignment(S.Alignment, 4 * I));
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
  SmallVector<Structure, 2> Structures;
  SmallVector<CCValAssign, 16> Locations;
  CCState State(F.getCallingConv(), F.isVarArg(), MF, Locations,
                F.getContext());
  IncomingHandler Handler(MIRBuilder);
  if (!assignArguments(Arguments, Parts, Structures, State) ||
      !handleAssignments(Handler, Parts, State, Locations, MIRBuilder))
    return false;
  for (const Structure &S : Structures)
    takeStructure(MIRBuilder, S);
  if (F.isVarArg())
    saveVariadicRegisters(MIRBuilder, State);
  return true;
}

MachineInstrBuilder @ID@CallLowering::prepareCall(MachineIRBuilder &MIRBuilder,
                                                  MachineOperand Callee,
                                                  CallingConv::ID CC) const {
  MachineFunction &MF = MIRBuilder.getMF();
  const auto &STI = MF.getSubtarget<@ID@Subtarget>();
  const TargetInstrInfo &TII = *STI.getInstrInfo();
  bool IsNear = MF.getTarget().getCodeModel() != CodeModel::Large &&
                TII.isBranchOffsetInRange(CALL, UsualProgramSize);
  if (!Callee.isReg() && !IsNear && !idiomOf(CALL_REGISTER).empty()) {
    Register Address = MF.getRegInfo().createVirtualRegister(&GPRRegClass);
    RuleSelector Selector(MIRBuilder.getMBB(), MIRBuilder.getInsertPt(),
                          MIRBuilder.getDL());
    if (!Selector.select(Selector.target(Callee), Address))
      reportFatalUsageError("no rule loads the address of a function");
    Callee = MachineOperand::CreateReg(Address, /*isDef=*/false);
  }
  unsigned Opcode = Callee.isReg() ? CALL_REGISTER : CALL;
  if (idiomOf(Opcode).empty())
    reportFatalUsageError("the ISA cannot call the address in a register");
  MachineInstrBuilder Call = MIRBuilder.buildInstrNoInsert(Opcode);
  Call.add(Callee);
  Call.addRegMask(STI.getRegisterInfo()->getCallPreservedMask(MF, CC));
  return Call;
}

void @ID@CallLowering::insertCall(MachineIRBuilder &MIRBuilder,
                                  MachineInstrBuilder Call) const {
  MIRBuilder.insertInstr(Call);
  if (!Call->getOperand(0).isReg())
    return;
  MachineFunction &MF = MIRBuilder.getMF();
  const auto &STI = MF.getSubtarget<@ID@Subtarget>();
  constrainOperandRegClass(MF, *STI.getRegisterInfo(), MF.getRegInfo(),
                           *STI.getInstrInfo(), *STI.getRegBankInfo(), *Call,
                           Call->getDesc(), Call->getOperand(0), 0);
}

bool @ID@CallLowering::lowerCall(MachineIRBuilder &MIRBuilder,
                                 CallLoweringInfo &Info) const {
  if (Info.IsMustTailCall)
    reportFatalUsageError("musttail calls are not supported");
  MachineFunction &MF = MIRBuilder.getMF();
  MachineInstrBuilder Start = MIRBuilder.buildInstr(ADJCALLSTACKDOWN);
  MachineInstrBuilder Call =
      prepareCall(MIRBuilder, Info.Callee, Info.CallConv);

  SmallVector<ArgInfo, 16> Parts;
  SmallVector<Structure, 2> Structures;
  SmallVector<CCValAssign, 16> Locations;
  CCState State(Info.CallConv, Info.IsVarArg, MF, Locations,
                MF.getFunction().getContext());
  OutgoingHandler Arguments(MIRBuilder, Call);
  if (!assignArguments(Info.OrigArgs, Parts, Structures, State))
    return false;
  passStructures(MIRBuilder, Structures);
  if (!handleAssignments(Arguments, Parts, State, Locations, MIRBuilder))
    return false;
  insertCall(MIRBuilder, Call);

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
