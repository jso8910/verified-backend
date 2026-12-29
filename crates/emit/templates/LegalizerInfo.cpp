#include "LegalizerInfo.h"
#include "ABI.h"
#include "MachineFunctionInfo.h"
#include "Rules.h"
#include "Subtarget.h"
#include "Unsupported.h"
#include "llvm/CodeGen/GlobalISel/GenericMachineInstrs.h"
#include "llvm/CodeGen/GlobalISel/LegalizerHelper.h"
#include "llvm/CodeGen/GlobalISel/MachineIRBuilder.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/IR/Intrinsics.h"
#include "llvm/CodeGen/MachineJumpTableInfo.h"
#include "llvm/CodeGen/MachineMemOperand.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/IR/DataLayout.h"
#include "llvm/Support/ErrorHandling.h"
#include "llvm/Support/MathExtras.h"

using namespace llvm;
using namespace llvm::@ID@;

namespace {

const LLT s1 = LLT::scalar(1);
const LLT s8 = LLT::scalar(8);
const LLT s16 = LLT::scalar(16);
const LLT s32 = LLT::scalar(32);
const LLT s64 = LLT::scalar(64);
const LLT s128 = LLT::scalar(128);
const LLT p0 = LLT::pointer(0, 32);

/// Whether an access must become two, because of its size or alignment. Larger
/// ones are split into words first.
bool needsSplit(const LegalityQuery &Query) {
  uint64_t Bits = Query.MMODescrs[0].MemoryTy.getSizeInBits();
  return Bits % 8 == 0 &&
         (!isPowerOf2_64(Bits) ||
          (Bits <= 32 && StrictAlignment &&
           Query.MMODescrs[0].AlignInBits < Bits));
}

/// Whether an access of several words also extends or truncates. LLVM cannot
/// split these.
bool needsCast(const LegalityQuery &Query) {
  uint64_t Bits = Query.MMODescrs[0].MemoryTy.getSizeInBits();
  return Bits > 32 && Query.Types[0].getSizeInBits() != Bits;
}

bool hasVector(const LegalityQuery &Query) { return Query.Types[0].isVector(); }

/// Whether the instruction has a vector whose elements are smaller than a byte,
/// such as Clang's vectors of `_Bool`. In memory, several share a byte, which
/// the code for vectors in this file does not know.
bool hasPackedVector(const MachineInstr &MI, const MachineRegisterInfo &MRI) {
  return any_of(MI.operands(), [&](const MachineOperand &Operand) {
    LLT Ty = Operand.isReg() ? MRI.getType(Operand.getReg()) : LLT();
    return Ty.isVector() && !Ty.getElementType().isByteSized();
  });
}

/// How an access is split. The first part is at the lower address.
struct Parts {
  MachineMemOperand *First;
  MachineMemOperand *Second;
  Register SecondAddress;
  /// How far left the bits of each part are in the value.
  unsigned FirstShift = 0;
  unsigned SecondShift = 0;

  Parts(GLoadStore &MI, MachineIRBuilder &Builder) {
    MachineFunction &MF = Builder.getMF();
    MachineMemOperand &MMO = MI.getMMO();
    uint64_t Size = MMO.getSize().getValue();
    uint64_t FirstSize = isPowerOf2_64(Size) ? Size / 2 : bit_floor(Size);
    First = MF.getMachineMemOperand(&MMO, 0, FirstSize);
    Second = MF.getMachineMemOperand(&MMO, FirstSize, Size - FirstSize);
    auto Distance = Builder.buildConstant(s32, FirstSize);
    SecondAddress =
        Builder.buildObjectPtrOffset(p0, MI.getPointerReg(), Distance)
            .getReg(0);
    if (Builder.getDataLayout().isBigEndian())
      FirstShift = 8 * (Size - FirstSize);
    else
      SecondShift = 8 * FirstSize;
  }
};

/// The integer type that can hold a value of type Ty and its parts.
LLT typeOfParts(LLT Ty) {
  return LLT::scalar(std::max<uint64_t>(32, PowerOf2Ceil(Ty.getSizeInBits())));
}

/// Extends after a load or truncates before a store, in a separate operation.
void separateCast(GLoadStore &MI, MachineIRBuilder &Builder) {
  MachineMemOperand &MMO = MI.getMMO();
  LLT Ty = MMO.getMemoryType();
  if (isa<GStore>(MI)) {
    auto Value = Builder.buildTrunc(Ty, MI.getReg(0));
    Builder.buildStore(Value, MI.getPointerReg(), MMO);
    return;
  }
  auto Value = Builder.buildLoad(Ty, MI.getPointerReg(), MMO);
  unsigned Cast = isa<GZExtLoad>(MI)   ? G_ZEXT
                  : isa<GSExtLoad>(MI) ? G_SEXT
                                       : G_ANYEXT;
  Builder.buildInstr(Cast, {MI.getReg(0)}, {Value});
}

/// Accesses the elements of a vector one by one. They are in order in memory on
/// every ISA. LLVM 23 reverses them on big-endian ones, which its pull request
/// 256195 has fixed since.
void splitVector(GLoadStore &MI, MachineIRBuilder &Builder) {
  Register Vector = MI.getReg(0);
  LLT Ty = Builder.getMRI()->getType(Vector), Element = Ty.getElementType();
  uint64_t Size = Element.getSizeInBytes();
  bool IsStore = isa<GStore>(MI);
  MachineInstrBuilder Stored;
  if (IsStore)
    Stored = Builder.buildUnmerge(Element, Vector);
  SmallVector<Register, 8> Loaded;
  for (unsigned Index = 0; Index < Ty.getNumElements(); ++Index) {
    MachineMemOperand *Part = Builder.getMF().getMachineMemOperand(
        &MI.getMMO(), Index * Size, Size);
    Register Address;
    Builder.materializeObjectPtrOffset(Address, MI.getPointerReg(), s32,
                                       Index * Size);
    if (IsStore)
      Builder.buildStore(Stored.getReg(Index), Address, *Part);
    else
      Loaded.push_back(Builder.buildLoad(Element, Address, *Part).getReg(0));
  }
  if (!IsStore)
    Builder.buildBuildVector(Vector, Loaded);
}

/// Erases the copies of a result if nothing else uses it.
bool eraseUnusedCopies(MachineInstr &MI) {
  const MachineRegisterInfo &MRI = MI.getMF()->getRegInfo();
  SmallVector<MachineInstr *, 4> Copies;
  for (MachineInstr &Use : MRI.use_nodbg_instructions(MI.getOperand(0).getReg())) {
    Register Copy = Use.isCopy() ? Use.getOperand(0).getReg() : Register();
    if (!Copy.isVirtual() || !MRI.use_nodbg_empty(Copy))
      return false;
    Copies.push_back(&Use);
  }
  for (MachineInstr *Copy : Copies)
    Copy->eraseFromParent();
  return true;
}

/// The alignment of temporaries. LLVM's own functions use the size of the value,
/// which can be more than the stack has.
const Align SlotAlign(4);

/// Writes a value to a temporary on the stack, and returns its address.
Register writeToStack(Register Value, LegalizerHelper &Helper,
                      MachinePointerInfo &Info) {
  MachineIRBuilder &Builder = Helper.MIRBuilder;
  TypeSize Size = Builder.getMRI()->getType(Value).getSizeInBytes();
  Register Address =
      Helper.createStackTemporary(Size, SlotAlign, Info).getReg(0);
  Builder.buildStore(Value, Address, Info, SlotAlign);
  return Address;
}

/// Writes the value to the stack and reads it back, which is what a bitcast
/// means. LLVM's shorter way has the wrong order of elements on big-endian ISAs.
void legalizeBitcast(MachineInstr &MI, LegalizerHelper &Helper) {
  MachinePointerInfo Info;
  Register Address = writeToStack(MI.getOperand(1).getReg(), Helper, Info);
  Helper.MIRBuilder.buildLoad(MI.getOperand(0), Address, Info, SlotAlign);
}

/// Reads or writes an element whose index is only known when the program runs.
/// If the index is too large, LLVM's code takes another element.
void legalizeVariableIndex(MachineInstr &MI, LegalizerHelper &Helper) {
  MachineIRBuilder &Builder = Helper.MIRBuilder;
  Register To = MI.getOperand(0).getReg(), Vector = MI.getOperand(1).getReg();
  Register Index = MI.getOperand(MI.getNumOperands() - 1).getReg();
  LLT Ty = Builder.getMRI()->getType(Vector);
  Align ElementAlign =
      commonAlignment(SlotAlign, Ty.getElementType().getSizeInBytes());
  MachinePointerInfo Info;
  Register Address = writeToStack(Vector, Helper, Info);
  Register Element = Helper.getVectorElementPointer(Address, Ty, Index);
  if (MI.getOpcode() == G_EXTRACT_VECTOR_ELT) {
    Builder.buildLoad(To, Element, MachinePointerInfo(), ElementAlign);
    return;
  }
  Builder.buildStore(MI.getOperand(2), Element, MachinePointerInfo(),
                     ElementAlign);
  Builder.buildLoad(To, Address, Info, SlotAlign);
}

bool hasConstantIndex(const MachineInstr &MI, const MachineRegisterInfo &MRI) {
  Register Index = MI.getOperand(MI.getNumOperands() - 1).getReg();
  auto Value = getIConstantVRegVal(Index, MRI);
  return Value &&
         Value->ult(MRI.getType(MI.getOperand(1).getReg()).getNumElements());
}

/// Writes the upper half of a signed product with that of an unsigned one. A
/// negative operand counts there as 2^n more than it is, which adds the other
/// operand to the upper half.
void lowerSignedHighProduct(MachineInstr &MI, MachineIRBuilder &Builder) {
  auto [Result, A, B] = MI.getFirst3Regs();
  LLT Ty = Builder.getMRI()->getType(Result);
  auto SignBit = Builder.buildConstant(s32, Ty.getSizeInBits() - 1);
  auto IfNegative = [&](Register Sign, Register Value) {
    return Builder.buildAnd(Ty, Builder.buildAShr(Ty, Sign, SignBit), Value);
  };
  auto Product = Builder.buildInstr(G_UMULH, {Ty}, {A, B});
  auto Rest = Builder.buildSub(Ty, Product, IfNegative(A, B));
  Builder.buildSub(Result, Rest, IfNegative(B, A));
}

/// Operations that are always errors, and what a C program uses to get them. No
/// rule says how to do them.
const std::pair<unsigned, StringLiteral> Unsupported[] = {
    {G_TRAP, "__builtin_trap"},
    {G_UBSANTRAP, "a trap of a sanitizer"},
    {G_FENCE, "a fence such as __atomic_thread_fence"},
    {G_READCYCLECOUNTER, "__builtin_readcyclecounter"},
    {G_READSTEADYCOUNTER, "__builtin_readsteadycounter"},
    {G_GET_ROUNDING, "__builtin_flt_rounds"},
    {G_SMULFIXSAT, "a fixed-point operation"},
    {G_UMULFIXSAT, "a fixed-point operation"},
    {G_SDIVFIX, "a fixed-point operation"},
    {G_UDIVFIX, "a fixed-point operation"},
    {G_SDIVFIXSAT, "a fixed-point operation"},
    {G_UDIVFIXSAT, "a fixed-point operation"},
};

/// The same for LLVM's intrinsics.
const std::pair<Intrinsic::ID, StringLiteral> UnsupportedIntrinsics[] = {
    {Intrinsic::returnaddress, "__builtin_return_address"},
    {Intrinsic::frameaddress, "__builtin_frame_address"},
    {Intrinsic::eh_return_i32, "__builtin_eh_return"},
    {Intrinsic::eh_unwind_init, "__builtin_unwind_init"},
    {Intrinsic::eh_dwarf_cfa, "__builtin_dwarf_cfa"},
    {Intrinsic::clear_cache, "__builtin___clear_cache"},
};

bool isDivision(unsigned Opcode) {
  return is_contained({G_SDIV, G_UDIV, G_SREM, G_UREM}, Opcode);
}

/// Whether MI divides or converts an integer that only `_BitInt` can be.
bool usesWideInteger(const MachineInstr &MI, const MachineRegisterInfo &MRI) {
  unsigned Opcode = MI.getOpcode();
  auto IsWide = [&](unsigned Operand) {
    return MRI.getType(MI.getOperand(Operand).getReg()).getSizeInBits() > 64;
  };
  if (Opcode == G_SITOFP || Opcode == G_UITOFP)
    return IsWide(1);
  return (isDivision(Opcode) || Opcode == G_FPTOSI || Opcode == G_FPTOUI) &&
         IsWide(0);
}

/// Reports an error, and goes on without the operation.
void reportAndErase(MachineInstr &MI, MachineIRBuilder &Builder,
                    const Twine &Message) {
  reportUnsupported(Builder.getMF().getFunction(), Message, MI.getDebugLoc());
  for (const MachineOperand &Result : MI.defs())
    Builder.buildUndef(Result.getReg());
  MI.eraseFromParent();
}

/// The error for MI, which no rule or library function can do.
std::string describe(const MachineInstr &MI, MachineIRBuilder &Builder) {
  const MachineRegisterInfo &MRI = *Builder.getMRI();
  unsigned Opcode = MI.getOpcode();
  StringRef Name = Builder.getTII().getName(Opcode);
  if (usesWideInteger(MI, MRI))
    return ((isDivision(Opcode) ? "division"
                                : "conversion from or to floating point") +
            Twine(" of _BitInt with more than 64 bits is not supported yet, "
                  "because the compiler cannot split it into smaller "
                  "operations (") +
            Name + ")")
        .str();
  // These two are only errors for some sizes, like the calculations.
  bool IsFixedPoint = Opcode == G_SMULFIX || Opcode == G_UMULFIX;
  StringRef What = IsFixedPoint ? "a fixed-point operation"
                                : "a calculation with 128-bit floating point";
  for (const auto &[Other, Description] : Unsupported)
    if (Other == Opcode)
      What = Description;
  auto IsHalf = [&](unsigned Operand) {
    return MRI.getType(MI.getOperand(Operand).getReg()) == s16;
  };
  if ((Opcode == G_FPEXT && IsHalf(1)) || (Opcode == G_FPTRUNC && IsHalf(0)))
    What = "__fp16";
  return (What + " is not supported (" + Name + ")").str();
}

/// Calls `modf` or `frexp`, which get the address for the second result. LLVM's
/// own code for `modf` can need more alignment than the stack has.
bool callWithSecondResult(MachineInstr &MI, LegalizerHelper &Helper,
                          RTLIB::Libcall Function, Type *Ty,
                          LostDebugLocObserver &LocObserver) {
  MachineIRBuilder &Builder = Helper.MIRBuilder;
  auto [First, Second, Value] = MI.getFirst3Regs();
  TypeSize Size = Builder.getMRI()->getType(Second).getSizeInBytes();
  MachinePointerInfo Info;
  Register Address =
      Helper.createStackTemporary(Size, SlotAlign, Info).getReg(0);
  Type *Pointer = PointerType::getUnqual(Ty->getContext());
  if (Helper.createLibcall(Function, {First, Ty, 0},
                           {{Value, Ty, 0}, {Address, Pointer, 1}}, LocObserver,
                           &MI) != LegalizerHelper::Legalized)
    return false;
  Builder.buildLoad(Second, Address, Info, SlotAlign);
  return true;
}

/// Calls `canonicalize`, which gets the addresses of its result and operand.
/// LLVM has no entry for this function.
bool callCanonicalize(MachineInstr &MI, LegalizerHelper &Helper, Type *Ty,
                      LostDebugLocObserver &LocObserver) {
  MachineIRBuilder &Builder = Helper.MIRBuilder;
  Register Result = MI.getOperand(0).getReg();
  Type *Pointer = PointerType::getUnqual(Ty->getContext());
  MachinePointerInfo FromInfo, ToInfo;
  Register From = writeToStack(MI.getOperand(1).getReg(), Helper, FromInfo);
  TypeSize Size = Builder.getMRI()->getType(Result).getSizeInBytes();
  Register To =
      Helper.createStackTemporary(Size, SlotAlign, ToInfo).getReg(0);
  // It says whether the operand has a canonical form. All of ours have one.
  Register Status = Builder.getMRI()->createGenericVirtualRegister(s32);
  if (Helper.createLibcall(Ty->isFloatTy() ? "canonicalizef" : "canonicalize",
                           {Status, Type::getInt32Ty(Ty->getContext()), 0},
                           {{To, Pointer, 0}, {From, Pointer, 1}},
                           CallingConv::C, LocObserver,
                           &MI) != LegalizerHelper::Legalized)
    return false;
  Builder.buildLoad(Result, To, ToInfo, SlotAlign);
  return true;
}

/// Calls a library function that is exactly the same as MI, for operations that
/// LLVM does not make calls for. Returns false if there is none.
bool callFunction(MachineInstr &MI, LegalizerHelper &Helper,
                  LostDebugLocObserver &LocObserver) {
  LLVMContext &Context = MI.getMF()->getFunction().getContext();
  Register Result = MI.getOperand(0).getReg();
  bool IsFloat = Helper.MIRBuilder.getMRI()->getType(Result) == s32;
  Type *Ty = IsFloat ? Type::getFloatTy(Context) : Type::getDoubleTy(Context);
  RTLIB::Libcall Function;
  switch (MI.getOpcode()) {
  case G_FMODF:
    return callWithSecondResult(
        MI, Helper, IsFloat ? RTLIB::MODF_F32 : RTLIB::MODF_F64, Ty,
        LocObserver);
  case G_FFREXP:
    return callWithSecondResult(
        MI, Helper, IsFloat ? RTLIB::FREXP_F32 : RTLIB::FREXP_F64, Ty,
        LocObserver);
  case G_FCANONICALIZE:
    return callCanonicalize(MI, Helper, Ty, LocObserver);
  case G_FMINIMUM:
    Function = IsFloat ? RTLIB::FMINIMUM_F32 : RTLIB::FMINIMUM_F64;
    break;
  case G_FMAXIMUM:
    Function = IsFloat ? RTLIB::FMAXIMUM_F32 : RTLIB::FMAXIMUM_F64;
    break;
  default:
    return false;
  }
  return Helper.createLibcall(Function, {Result, Ty, 0},
                              {{MI.getOperand(1).getReg(), Ty, 0},
                               {MI.getOperand(2).getReg(), Ty, 1}},
                              LocObserver, &MI) == LegalizerHelper::Legalized;
}

} // namespace

@ID@LegalizerInfo::@ID@LegalizerInfo(const @ID@Subtarget &ST) {
  auto Has = [](std::initializer_list<RuleOp> Ops) {
    return all_of(Ops, RuleSelector::covers);
  };

  // Values of other sizes. All uses of these disappear with their operands.
  getActionDefinitionsBuilder({G_ZEXT, G_SEXT, G_ANYEXT})
      .legalIf([](const LegalityQuery &) { return false; })
      .maxScalar(0, s32);
  // Some stay where only unused copies need the result. Nothing selects them.
  getActionDefinitionsBuilder(G_TRUNC)
      .legalIf([](const LegalityQuery &Query) {
        return Query.Types[1] == s32;
      })
      .maxScalar(1, s32);
  for (unsigned Op : {G_MERGE_VALUES, G_UNMERGE_VALUES}) {
    unsigned Big = Op == G_MERGE_VALUES ? 0 : 1;
    getActionDefinitionsBuilder(Op)
        // Erases a value that only unused copies need. The others disappear with
        // their uses.
        .customIf([Op](const LegalityQuery &Query) {
          return Op == G_MERGE_VALUES && Query.Types[1] == s32 &&
                 isPowerOf2_32(Query.Types[0].getSizeInBits());
        })
        .widenScalarToNextPow2(1 - Big, 32)
        .widenScalarToNextPow2(Big, 32)
        .clampScalar(1 - Big, s32, s32)
        .clampScalar(Big, s32, s32);
  }
  getActionDefinitionsBuilder(G_SEXT_INREG)
      .legalFor({s32})
      // LLVM can only split a width that is a multiple of 32 bits.
      .widenScalarToNextPow2(0)
      .clampScalar(0, s32, s32)
      .lower();
  getActionDefinitionsBuilder({G_CONSTANT, G_IMPLICIT_DEF, G_FREEZE,
                               G_CONSTANT_FOLD_BARRIER, G_PHI})
      .legalFor({s32, p0})
      .scalarize(0)
      .widenScalarToNextPow2(0)
      .clampScalar(0, s32, s32);

  getActionDefinitionsBuilder({G_ADD, G_SUB, G_AND, G_OR, G_XOR})
      .legalFor({s32})
      .widenScalarToNextPow2(0)
      .clampScalar(0, s32, s32);
  getActionDefinitionsBuilder({G_SHL, G_LSHR, G_ASHR})
      .legalFor({{s32, s32}})
      .widenScalarToNextPow2(0)
      .clampScalar(1, s32, s32)
      .clampScalar(0, s32, s32);
  getActionDefinitionsBuilder(G_ICMP)
      .legalFor({{s32, s32}, {s32, p0}})
      .widenScalarToNextPow2(1)
      .clampScalar(1, s32, s32)
      .clampScalar(0, s32, s32);
  getActionDefinitionsBuilder(G_SELECT)
      .legalFor({{s32, s32}, {p0, s32}})
      .scalarize(0)
      .widenScalarToNextPow2(0)
      .clampScalar(0, s32, s32)
      .clampScalar(1, s32, s32);

  // Splitting a 64-bit product needs the upper half of a 32-bit one.
  bool HasMul = Has({RuleOp::Mul}), HasMulhu = Has({RuleOp::Mulhu});
  getActionDefinitionsBuilder(G_MUL)
      .legalFor(HasMul, {s32})
      .libcallFor({s32})
      .libcallFor(!HasMul || !HasMulhu, {s64})
      .widenScalarToNextPow2(0)
      .clampScalar(0, s32, HasMul && HasMulhu ? s32 : s64);
  // LLVM writes these as a product of twice the size, up to 32 bits. It splits
  // only larger ones without a sign.
  getActionDefinitionsBuilder(G_UMULH)
      .legalFor(HasMulhu, {s32})
      .lowerIf(LegalityPredicates::scalarNarrowerThan(0, 33))
      .maxScalar(0, s32);
  getActionDefinitionsBuilder(G_SMULH)
      .legalFor(Has({RuleOp::Mulhs}), {s32})
      .lowerIf(LegalityPredicates::scalarNarrowerThan(0, 33))
      .custom();
  getActionDefinitionsBuilder({G_UMULO, G_SMULO})
      .widenScalarToNextPow2(0, 32)
      .lower();
  for (auto [Opcode, Op] :
       {std::pair(G_UDIV, RuleOp::Divu), std::pair(G_SDIV, RuleOp::Divs)})
    getActionDefinitionsBuilder(Opcode)
        .legalFor(Has({Op}), {s32})
        .customIf(LegalityPredicates::scalarWiderThan(0, 64))
        .libcallFor({s32, s64})
        .widenScalarToNextPow2(0)
        .clampScalar(0, s32, s64);
  for (auto [Opcode, Op, Div] :
       {std::tuple(G_UREM, RuleOp::Remu, RuleOp::Divu),
        std::tuple(G_SREM, RuleOp::Rems, RuleOp::Divs)}) {
    // Otherwise what remains is a - a / b * b.
    bool HasDivision = Has({Div, RuleOp::Mul});
    getActionDefinitionsBuilder(Opcode)
        .legalFor(Has({Op}), {s32})
        .lowerIf([=](const LegalityQuery &Query) {
          return HasDivision && Query.Types[0] == s32;
        })
        .customIf(LegalityPredicates::scalarWiderThan(0, 64))
        .libcallFor({s32, s64})
        .widenScalarToNextPow2(0)
        .clampScalar(0, s32, s64);
  }

  // LLVM writes these with the operations above.
  getActionDefinitionsBuilder(
      {G_UADDE, G_UADDO, G_USUBE, G_USUBO, G_UDIVREM, G_SDIVREM})
      .lower();
  getActionDefinitionsBuilder({G_SADDE, G_SADDO, G_SSUBE, G_SSUBO})
      .minScalar(0, s32)
      .lower();

  // The rest is legal for 32 bits exactly if there is a rule. Then LLVM also
  // uses it for smaller values, where it can. Without a rule, LLVM writes the
  // operation with others.
  auto IsCovered = [](unsigned Opcode) {
    return RuleSelector::covers(operationOf(Opcode).value());
  };
  auto DefinitionsOf = [&](unsigned Opcode) -> LegalizeRuleSet & {
    return getActionDefinitionsBuilder(Opcode).legalIf(
        [IsLegal = IsCovered(Opcode)](const LegalityQuery &Query) {
          return IsLegal && all_of(Query.Types, [](LLT Ty) { return Ty == s32; });
        });
  };
  // LLVM cannot use a larger one of these.
  for (unsigned Opcode : {G_FSHL, G_FSHR, G_ROTL, G_ROTR, G_SCMP, G_UCMP})
    DefinitionsOf(Opcode).lower();
  for (unsigned Opcode :
       {G_UADDSAT, G_SADDSAT, G_USUBSAT, G_SSUBSAT, G_SSHLSAT, G_USHLSAT, G_ABS,
        G_ABDS, G_ABDU, G_SMIN, G_SMAX, G_UMIN, G_UMAX})
    DefinitionsOf(Opcode).minScalar(IsCovered(Opcode), 0, s32).lower();
  for (unsigned Opcode : {G_BSWAP, G_BITREVERSE})
    DefinitionsOf(Opcode)
        .minScalar(IsCovered(Opcode), 0, s32)
        .widenScalarToNextPow2(0)
        .maxScalar(0, s32)
        .lower();
  DefinitionsOf(G_CTLS)
      .minScalar(IsCovered(G_CTLS), 0, s32)
      .minScalar(IsCovered(G_CTLS), 1, s32)
      .lower();
  for (unsigned Opcode :
       {G_CTLZ, G_CTTZ, G_CTLZ_ZERO_POISON, G_CTTZ_ZERO_POISON, G_CTPOP})
    DefinitionsOf(Opcode)
        .clampScalar(0, s32, s32)
        .widenScalarToNextPow2(1)
        // LLVM can only halve these.
        .maxScalar(1, s64)
        .scalarSameSizeAs(1, 0)
        .lower();
  // LLVM cannot write these with others. It makes them only if they are legal.
  for (unsigned Opcode : {G_UAVGFLOOR, G_UAVGCEIL, G_SAVGFLOOR, G_SAVGCEIL,
                          G_CLMUL, G_SBFX, G_UBFX})
    DefinitionsOf(Opcode);
  for (const auto &[Opcode, Description] : Unsupported)
    getActionDefinitionsBuilder(Opcode).custom();
  // Rules have no fixed-point operations. LLVM can write only two with others,
  // and only up to 32 bits, because it needs a product of twice the size.
  getActionDefinitionsBuilder({G_SMULFIX, G_UMULFIX})
      .customIf(LegalityPredicates::scalarWiderThan(0, 32))
      .lower();

  getActionDefinitionsBuilder({G_LOAD, G_STORE})
      .customIf(hasVector)
      .customIf(needsCast)
      .customIf(needsSplit)
      .legalForTypesWithMemDesc({{s32, p0, s8, 8},
                                 {s32, p0, s16, 8},
                                 {s32, p0, s32, 8},
                                 {p0, p0, s32, 8}})
      .lowerIfMemSizeNotByteSizePow2()
      .widenScalarToNextPow2(0)
      .clampScalar(0, s32, s32);
  getActionDefinitionsBuilder({G_SEXTLOAD, G_ZEXTLOAD})
      .customIf(needsCast)
      .customIf(needsSplit)
      .legalForTypesWithMemDesc({{s32, p0, s8, 8}, {s32, p0, s16, 8}})
      .widenScalarToNextPow2(0)
      .clampScalar(0, s32, s32)
      .lower();
  // LLVM copies some structures as vectors, also in plain C. These are the other
  // operations that this can cause. Calculations with vectors are errors.
  getActionDefinitionsBuilder(
      {G_BITCAST, G_EXTRACT_VECTOR_ELT, G_INSERT_VECTOR_ELT})
      .custom();
  getActionDefinitionsBuilder(G_SHUFFLE_VECTOR).lower();
  getActionDefinitionsBuilder({G_PTR_ADD, G_PTRMASK}).legalFor({{p0, s32}});
  getActionDefinitionsBuilder(G_PTRTOINT)
      .legalFor({{s32, p0}})
      .scalarize(0)
      .clampScalar(0, s32, s32);
  getActionDefinitionsBuilder(G_INTTOPTR)
      .legalFor({{p0, s32}})
      .scalarize(0)
      .clampScalar(1, s32, s32);
  getActionDefinitionsBuilder({G_GLOBAL_VALUE, G_BLOCK_ADDR, G_JUMP_TABLE,
                               G_CONSTANT_POOL, G_FRAME_INDEX, G_BRINDIRECT})
      .legalFor({p0});
  getActionDefinitionsBuilder({G_MEMCPY, G_MEMMOVE, G_MEMSET}).libcall();
  getActionDefinitionsBuilder({G_MEMCPY_INLINE, G_MEMSET_INLINE}).lower();
  getActionDefinitionsBuilder({G_DYN_STACKALLOC, G_STACKSAVE, G_STACKRESTORE})
      .lower();
  getActionDefinitionsBuilder(G_VASTART).customFor({p0});
  getActionDefinitionsBuilder(G_PREFETCH).custom();

  getActionDefinitionsBuilder(G_BR).alwaysLegal();
  getActionDefinitionsBuilder(G_BRCOND).legalFor({s32}).minScalar(0, s32);
  getActionDefinitionsBuilder(G_BRJT).customFor({{p0, s32}});

  // Library calls with 128-bit numbers are not supported, because LLVM does not
  // pass them by pointer. They are errors.
  auto Is128Bit = [](unsigned TypeIndex) {
    return LegalityPredicates::typeIs(TypeIndex, s128);
  };
  getActionDefinitionsBuilder(
      {G_FADD,       G_FSUB,          G_FMUL,          G_FDIV,
       G_FREM,       G_FMA,           G_FSQRT,         G_FMAXNUM,
       G_FMINNUM,    G_FMAXIMUMNUM,   G_FMINIMUMNUM,   G_FCEIL,
       G_FFLOOR,     G_FRINT,         G_FNEARBYINT,    G_INTRINSIC_TRUNC,
       G_FPOW,       G_INTRINSIC_ROUND, G_INTRINSIC_ROUNDEVEN,
       G_FSIN,       G_FCOS,           G_FTAN,          G_FASIN,
       G_FACOS,      G_FATAN,          G_FATAN2,        G_FSINH,
       G_FCOSH,      G_FTANH,          G_FEXP,          G_FEXP2,
       G_FEXP10,     G_FLOG,           G_FLOG2,         G_FLOG10})
      .libcallFor({s32, s64})
      .customIf(Is128Bit(0));
  // `long` has 32 bits, and `long long` 64.
  getActionDefinitionsBuilder({G_LROUND, G_INTRINSIC_LRINT})
      .libcallFor({{s32, s32}, {s32, s64}})
      .customIf(Is128Bit(1));
  getActionDefinitionsBuilder({G_LLROUND, G_INTRINSIC_LLRINT})
      .libcallFor({{s64, s32}, {s64, s64}})
      .customIf(Is128Bit(1));
  getActionDefinitionsBuilder({G_FPOWI, G_FLDEXP})
      .libcallFor({{s32, s32}, {s64, s32}})
      .customIf(Is128Bit(0));
  getActionDefinitionsBuilder(
      {G_FMODF, G_FFREXP, G_FCANONICALIZE, G_FMINIMUM, G_FMAXIMUM})
      .customIf(LegalityPredicates::typeInSet(0, {s32, s64, s128}));
  getActionDefinitionsBuilder({G_FNEG, G_FABS, G_FCONSTANT})
      .lowerFor({s32, s64})
      .customIf(Is128Bit(0));
  getActionDefinitionsBuilder({G_FCOPYSIGN, G_IS_FPCLASS, G_FMAD}).lower();
  getActionDefinitionsBuilder(G_FPTRUNC)
      .libcallFor({{s32, s64}})
      .customIf(LegalityPredicates::typeIs(0, s16))
      .customIf(Is128Bit(1));
  getActionDefinitionsBuilder(G_FPEXT)
      .libcallFor({{s64, s32}})
      .customIf(LegalityPredicates::typeIs(1, s16))
      .customIf(Is128Bit(0));
  getActionDefinitionsBuilder(G_FCMP)
      .customIf(Is128Bit(1))
      .clampScalar(0, s32, s32)
      .libcallFor({{s32, s32}, {s32, s64}});
  getActionDefinitionsBuilder({G_FPTOSI, G_FPTOUI})
      .customIf(Is128Bit(1))
      .customIf(LegalityPredicates::scalarWiderThan(0, 64))
      .widenScalarToNextPow2(0)
      .minScalar(0, s32)
      .libcallFor({{s32, s32}, {s64, s32}, {s32, s64}, {s64, s64}});
  getActionDefinitionsBuilder({G_SITOFP, G_UITOFP})
      .customIf(Is128Bit(0))
      .customIf(LegalityPredicates::scalarWiderThan(1, 64))
      .widenScalarToNextPow2(1)
      .minScalar(1, s32)
      .libcallFor({{s32, s32}, {s64, s32}, {s32, s64}, {s64, s64}});

  verify(*ST.getInstrInfo());
}

bool @ID@LegalizerInfo::legalizeCustom(
    LegalizerHelper &Helper, MachineInstr &MI,
    LostDebugLocObserver &LocObserver) const {
  MachineIRBuilder &Builder = Helper.MIRBuilder;
  if (hasPackedVector(MI, *Builder.getMRI()))
    return false;
  auto *Access = dyn_cast<GLoadStore>(&MI);
  LLT Ty = Access ? Builder.getMRI()->getType(Access->getReg(0)) : LLT();
  if (Access && Ty.isVector())
    splitVector(*Access, Builder);
  else if (Access && needsCast({MI.getOpcode(), {Ty}, {Access->getMMO()}}))
    separateCast(*Access, Builder);
  else if (auto *Load = dyn_cast<GAnyLoad>(&MI))
    splitLoad(*Load, Builder);
  else if (auto *Store = dyn_cast<GStore>(&MI))
    splitStore(*Store, Builder);
  else if (MI.getOpcode() == G_BRJT)
    legalizeJumpTable(MI, Builder);
  else if (MI.getOpcode() == G_VASTART)
    legalizeVAStart(MI, Builder);
  else if (MI.getOpcode() == G_SMULH)
    lowerSignedHighProduct(MI, Builder);
  else if (MI.getOpcode() == G_BITCAST)
    legalizeBitcast(MI, Helper);
  else if (MI.getOpcode() == G_EXTRACT_VECTOR_ELT ||
           MI.getOpcode() == G_INSERT_VECTOR_ELT) {
    if (hasConstantIndex(MI, *Builder.getMRI()))
      return Helper.lowerExtractInsertVectorElt(MI) ==
             LegalizerHelper::Legalized;
    legalizeVariableIndex(MI, Helper);
  } else if (MI.getOpcode() == G_PREFETCH)
    ; // It is only a hint, and no rule can have it.
  else if (MI.getOpcode() == G_MERGE_VALUES) {
    if (!eraseUnusedCopies(MI))
      return false;
  } else if (is_contained({G_FMODF, G_FFREXP, G_FCANONICALIZE, G_FMINIMUM,
                           G_FMAXIMUM},
                          MI.getOpcode()) &&
             Builder.getMRI()->getType(MI.getOperand(0).getReg()) != s128) {
    if (!callFunction(MI, Helper, LocObserver))
      return false;
  } else {
    reportAndErase(MI, Builder, describe(MI, Builder));
    return true;
  }
  MI.eraseFromParent();
  return true;
}

void @ID@LegalizerInfo::splitLoad(GAnyLoad &MI,
                                  MachineIRBuilder &Builder) const {
  Register Result = MI.getDstReg();
  LLT Ty = Builder.getMRI()->getType(Result);
  LLT Whole = typeOfParts(Ty);
  Parts P(MI, Builder);
  // Only the upper part decides about the bits above both.
  auto LoadPart = [&](Register Address, MachineMemOperand &MMO,
                      unsigned Shift) {
    unsigned Opcode = Shift == 0 ? unsigned(G_ZEXTLOAD) : MI.getOpcode();
    auto Part = Builder.buildLoadInstr(Opcode, Whole, Address, MMO);
    if (Shift == 0)
      return Part.getReg(0);
    return Builder.buildShl(Whole, Part, Builder.buildConstant(s32, Shift))
        .getReg(0);
  };
  Register First = LoadPart(MI.getPointerReg(), *P.First, P.FirstShift);
  Register Second = LoadPart(P.SecondAddress, *P.Second, P.SecondShift);
  auto Value = Builder.buildOr(Whole, First, Second);
  if (Ty.isPointer())
    Builder.buildIntToPtr(Result, Value);
  else
    Builder.buildAnyExtOrTrunc(Result, Value);
}

void @ID@LegalizerInfo::splitStore(GStore &MI,
                                   MachineIRBuilder &Builder) const {
  Register Value = MI.getValueReg();
  LLT Ty = Builder.getMRI()->getType(Value);
  LLT Whole = typeOfParts(Ty);
  if (Ty.isPointer())
    Value = Builder.buildPtrToInt(s32, Value).getReg(0);
  else
    Value = Builder.buildAnyExtOrTrunc(Whole, Value).getReg(0);
  Parts P(MI, Builder);
  auto StorePart = [&](Register Address, MachineMemOperand &MMO,
                       unsigned Shift) {
    Register Part = Value;
    if (Shift != 0)
      Part = Builder.buildLShr(Whole, Value, Builder.buildConstant(s32, Shift))
                 .getReg(0);
    Builder.buildStore(Part, Address, MMO);
  };
  StorePart(MI.getPointerReg(), *P.First, P.FirstShift);
  StorePart(P.SecondAddress, *P.Second, P.SecondShift);
}

void @ID@LegalizerInfo::legalizeJumpTable(MachineInstr &MI,
                                          MachineIRBuilder &Builder) const {
  MachineFunction &MF = Builder.getMF();
  // The target machine refuses position-independent code, which has others.
  assert(MF.getJumpTableInfo()->getEntryKind() ==
             MachineJumpTableInfo::EK_BlockAddress &&
         "unknown kind of jump table");
  // Each entry is the address of a block.
  auto Distance = Builder.buildShl(s32, MI.getOperand(2),
                                   Builder.buildConstant(s32, 2));
  auto Address = Builder.buildPtrAdd(p0, MI.getOperand(0), Distance);
  auto Target = Builder.buildLoad(p0, Address,
                                  MachinePointerInfo::getJumpTable(MF),
                                  Align(4), MachineMemOperand::MOInvariant);
  Builder.buildBrIndirect(Target.getReg(0));
}

void @ID@LegalizerInfo::legalizeVAStart(MachineInstr &MI,
                                        MachineIRBuilder &Builder) const {
  // A va_list points to the next argument.
  auto *Info = Builder.getMF().getInfo<@ID@MachineFunctionInfo>();
  auto Address = Builder.buildFrameIndex(p0, Info->VariadicArguments);
  Builder.buildStore(Address, MI.getOperand(0), **MI.memoperands_begin());
}

bool @ID@LegalizerInfo::legalizeIntrinsic(LegalizerHelper &Helper,
                                          MachineInstr &MI) const {
  MachineIRBuilder &Builder = Helper.MIRBuilder;
  Intrinsic::ID ID = cast<GIntrinsic>(MI).getIntrinsicID();
  if (ID != Intrinsic::vacopy) {
    std::string What = ("the intrinsic " + Intrinsic::getBaseName(ID)).str();
    for (const auto &[Other, Description] : UnsupportedIntrinsics)
      if (Other == ID)
        What = Description.str();
    What += " is not supported";
    if (Intrinsic::getBaseName(ID).starts_with("llvm.eh."))
      What += ", because the tables for unwinding the stack are missing";
    reportAndErase(MI, Builder, What);
    return true;
  }
  Register To = MI.getOperand(1).getReg(), From = MI.getOperand(2).getReg();
  auto List = Builder.buildLoad(p0, From, MachinePointerInfo(), Align(4));
  Builder.buildStore(List, To, MachinePointerInfo(), Align(4));
  MI.eraseFromParent();
  return true;
}
