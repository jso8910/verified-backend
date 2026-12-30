// Errors about programs that use something that this compiler does not support.

#include "Unsupported.h"
#include "ABI.h"
#include "MCTargetDesc/InternalError.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "llvm/ADT/FloatingPointMode.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/IR/Attributes.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/DiagnosticHandler.h"
#include "llvm/IR/DiagnosticPrinter.h"
#include "llvm/IR/Function.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/IR/InstrTypes.h"
#include "llvm/IR/Instructions.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/LLVMContext.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Operator.h"
#include <memory>
#include <string>
#include <utility>

using namespace llvm;

namespace {

/// An error that names the function in the same way for Clang and for llc.
class FeatureError : public DiagnosticInfoUnsupported {
public:
  using DiagnosticInfoUnsupported::DiagnosticInfoUnsupported;

  void print(DiagnosticPrinter &DP) const override {
    if (isLocationAvailable())
      DP << getLocationStr();
    else
      DP << getFunction().getParent()->getSourceFileName();
    DP << ": " << getMessage();
  }
};

/// What a C program uses to get an intrinsic that no rule can have. The text is
/// empty if the intrinsic can work.
StringRef nameOf(const IntrinsicInst &I) {
  switch (I.getIntrinsicID()) {
  case Intrinsic::trap:
  case Intrinsic::debugtrap:
  case Intrinsic::ubsantrap:
    // With -ftrap-function, it becomes a call.
    if (I.hasFnAttr("trap-func-name"))
      return "";
    return I.getIntrinsicID() == Intrinsic::trap        ? "__builtin_trap"
           : I.getIntrinsicID() == Intrinsic::debugtrap ? "__builtin_debugtrap"
                                                        : "a trap of a sanitizer";
  case Intrinsic::readcyclecounter:
    return "__builtin_readcyclecounter";
  case Intrinsic::readsteadycounter:
    return "__builtin_readsteadycounter";
  case Intrinsic::get_rounding:
    return "__builtin_flt_rounds";
  case Intrinsic::returnaddress:
    return "__builtin_return_address";
  case Intrinsic::frameaddress:
    return "__builtin_frame_address";
  case Intrinsic::stackaddress:
    return "__builtin_stack_address";
  case Intrinsic::clmul:
    return "__builtin_elementwise_clmul";
  case Intrinsic::pext:
    return "__builtin_elementwise_pext";
  case Intrinsic::pdep:
    return "__builtin_elementwise_pdep";
  case Intrinsic::clear_cache:
    return "__builtin___clear_cache";
  case Intrinsic::eh_return_i32:
    return "__builtin_eh_return";
  case Intrinsic::eh_unwind_init:
    return "__builtin_unwind_init";
  case Intrinsic::eh_dwarf_cfa:
    return "__builtin_dwarf_cfa";
  case Intrinsic::smul_fix:
  case Intrinsic::umul_fix:
    // LLVM can write smaller ones with normal multiplications.
    if (I.getType()->getScalarSizeInBits() <= 32)
      return "";
    [[fallthrough]];
  case Intrinsic::smul_fix_sat:
  case Intrinsic::umul_fix_sat:
  case Intrinsic::sdiv_fix:
  case Intrinsic::udiv_fix:
  case Intrinsic::sdiv_fix_sat:
  case Intrinsic::udiv_fix_sat:
    return "a fixed-point operation";
  default:
    return "";
  }
}

/// Whether an argument or result with this attribute goes to the same place as
/// without it. All others are errors, also those of new versions of LLVM.
bool keepsPlace(Attribute A) {
  if (A.isStringAttribute())
    return false;
  switch (A.getKindAsEnum()) {
  // The calling convention handles these.
  case Attribute::SExt:
  case Attribute::StructRet:
  case Attribute::ZExt:
  // These only tell the optimizer something about the value or the memory.
  case Attribute::Alignment:
  case Attribute::AllocAlign:
  case Attribute::AllocatedPointer:
  case Attribute::Captures:
  case Attribute::DeadOnReturn:
  case Attribute::DeadOnUnwind:
  case Attribute::Dereferenceable:
  case Attribute::DereferenceableOrNull:
  case Attribute::Initializes:
  case Attribute::NoAlias:
  case Attribute::NoFPClass:
  case Attribute::NoFree:
  case Attribute::NonNull:
  case Attribute::NoUndef:
  case Attribute::Range:
  case Attribute::ReadNone:
  case Attribute::ReadOnly:
  case Attribute::Returned:
  case Attribute::Writable:
  case Attribute::WriteOnly:
    return true;
  default:
    return false;
  }
}

/// Why a function or call with these attributes is an error, or an empty text.
std::string problemOf(const AttributeList &Attributes) {
  for (unsigned Index : Attributes.indexes()) {
    if (Index == AttributeList::FunctionIndex)
      continue;
    for (Attribute A : Attributes.getAttributes(Index)) {
      if (keepsPlace(A))
        continue;
      std::string Problem = "an argument or result with the attribute " +
                            A.getAsString() + " is not supported";
      if (A.hasAttribute(Attribute::Nest))
        Problem += " (__builtin_call_with_static_chain)";
      return Problem;
    }
  }
  return "";
}

bool hasVector(Type *Ty) {
  return Ty->isVectorTy() || any_of(Ty->subtypes(), hasVector);
}

/// Whether I calculates with a type, and does not only copy it.
bool calculatesWith(const Instruction &I, function_ref<bool(Type *)> IsType) {
  // This only copies a bit.
  if (auto *Intrinsic = dyn_cast<IntrinsicInst>(&I);
      Intrinsic && Intrinsic->getIntrinsicID() == Intrinsic::copysign)
    return false;
  bool IsCalculation = isa<UnaryOperator, BinaryOperator, FCmpInst>(I) ||
                       (isa<CastInst>(I) && !isa<BitCastInst>(I)) ||
                       (isa<IntrinsicInst>(I) && isa<FPMathOperator>(I));
  return IsCalculation &&
         (IsType(I.getType()) || any_of(I.operands(), [&](const Use &Operand) {
            return IsType(Operand->getType());
          }));
}

/// Why I is an error, or an empty text. What this misses is an error of a later
/// pass, without a line.
std::string problemOf(const Instruction &I) {
  if (auto *Call = dyn_cast<CallBase>(&I)) {
    if (Call->isInlineAsm())
      return "inline assembly is not supported";
    if (Call->isMustTailCall())
      return "musttail calls are not supported";
    if (!isa<IntrinsicInst>(Call)) {
      auto IsVector = [](const Use &Value) {
        return hasVector(Value->getType());
      };
      if (hasVector(Call->getType()) || any_of(Call->args(), IsVector))
        return "passing vectors to functions is not supported yet";
      CallingConv::ID CC = Call->getCallingConv();
      if (CC != CallingConv::C && CC != CallingConv::Fast)
        return "this calling convention is not supported";
      if (std::string Problem = problemOf(Call->getAttributes());
          !Problem.empty())
        return Problem;
      // LLVM IR can have an attribute only where the function is declared.
      if (const Function *Callee = Call->getCalledFunction())
        if (std::string Problem = problemOf(Callee->getAttributes());
            !Problem.empty())
          return Problem;
    }
  }
  auto *Intrinsic = dyn_cast<IntrinsicInst>(&I);
  StringRef Operation =
      Intrinsic ? Intrinsic::getBaseName(Intrinsic->getIntrinsicID())
                : I.getOpcodeName();
  if (StringRef Name = Intrinsic ? nameOf(*Intrinsic) : ""; !Name.empty()) {
    std::string Message = (Name + " is not supported").str();
    if (Operation.starts_with("llvm.eh."))
      Message += ", because the tables for unwinding the stack are missing";
    return Message;
  }
  if (isa<FenceInst>(I))
    return "a fence such as __atomic_thread_fence is not supported";
  if (auto *Alloca = dyn_cast<AllocaInst>(&I))
    if (Alloca->isStaticAlloca() &&
        Alloca->getAlign().value() > @ID@::StackAlignment)
      return "a stack object needs more alignment than the stack has";

  unsigned Opcode = I.getOpcode();
  bool IsDivision =
      is_contained({Instruction::SDiv, Instruction::UDiv, Instruction::SRem,
                    Instruction::URem},
                   Opcode);
  bool IsConversion =
      is_contained({Instruction::FPToSI, Instruction::FPToUI,
                    Instruction::SIToFP, Instruction::UIToFP},
                   Opcode);
  bool IsWide = calculatesWith(I, [](Type *Ty) {
    return Ty->isIntOrIntVectorTy() && Ty->getScalarSizeInBits() > 64;
  });
  if ((IsDivision || IsConversion) && IsWide)
    return std::string(IsDivision ? "division"
                                  : "conversion from or to floating point") +
           " of _BitInt with more than 64 bits is not supported yet, because "
           "the compiler cannot split it into smaller operations";
  // LLVM has an operation for a constant, also if I only copies it.
  bool HasHalfConstant = any_of(I.operands(), [](const Use &Operand) {
    return isa<ConstantFP>(Operand) && Operand->getType()->isHalfTy();
  });
  if (HasHalfConstant ||
      calculatesWith(I, [](Type *Ty) { return Ty->isHalfTy(); }))
    return "__fp16 is not supported";
  if (calculatesWith(I, [](Type *Ty) { return Ty->isFP128Ty(); }))
    return ("a calculation with 128-bit floating point is not supported (" +
            Operation + ")")
        .str();
  return "";
}

} // namespace

void llvm::@ID@::reportUnsupported(const Function &F, const Twine &Message,
                                   const DiagnosticLocation &Where) {
  std::string Text = ("in function '" + F.getName() + "': " + Message).str();
  F.getContext().diagnose(FeatureError(F, Text, Where));
}

bool llvm::@ID@::checkFeatures(const Function &F) {
  bool IsSupported = true;
  auto Report = [&](const Twine &Message, const DiagnosticLocation &Where) {
    reportUnsupported(F, Message, Where);
    IsSupported = false;
  };
  auto Refuse = [&](bool IsUsed, const Twine &What) {
    if (IsUsed)
      Report(What + " is not supported", {});
  };
  Refuse(F.hasStackProtectorFnAttr(), "-fstack-protector");
  Refuse(F.hasFnAttribute(Attribute::SpeculativeLoadHardening),
         "speculative load hardening");
  Refuse(F.hasFnAttribute(Attribute::SafeStack), "-fsanitize=safe-stack");
  Refuse(F.hasFnAttribute("split-stack"), "-fsplit-stack");
  Refuse(F.hasFnAttribute("stackrealign"), "-mstackrealign");
  StringRef Cleared =
      F.getFnAttribute("zero-call-used-regs").getValueAsString();
  Refuse(!Cleared.empty() && Cleared != "skip",
         "the attribute zero_call_used_regs");
  Refuse(F.hasFnAttribute("target-features") || F.hasFnAttribute("target-cpu"),
         "the attribute target");
  CallingConv::ID CC = F.getCallingConv();
  Refuse(CC != CallingConv::C && CC != CallingConv::Fast,
         "this calling convention");
  if (std::string Problem = problemOf(F.getAttributes()); !Problem.empty())
    Report(Problem, {});
  // The functions for floating point do not look at this setting.
  if (F.getDenormalFPEnv() != DenormalFPEnv::getDefault())
    Report("treating denormal numbers as zero is not supported, because they "
           "are always kept (-fdenormal-fp-math)",
           {});
  if (hasVector(F.getFunctionType()))
    Report("passing vectors to functions is not supported yet", {});
  for (const Instruction &I : instructions(F)) {
    // The later passes drop such instructions.
    if (I.use_empty() && !I.mayHaveSideEffects() && !I.isTerminator())
      continue;
    if (std::string Problem = problemOf(I); !Problem.empty())
      Report(Problem, I.getDebugLoc());
  }
  return IsSupported;
}

void llvm::@ID@::checkUnwinding(const Module &M) {
  for (const Function &Unwinder : M) {
    if (!Unwinder.getName().starts_with("_Unwind_"))
      continue;
    std::string Message = (Unwinder.getName() + " is not supported, because "
                           "the tables for unwinding the stack are missing")
                              .str();
    SmallPtrSet<const User *, 8> Seen;
    SmallVector<const User *, 8> Users(Unwinder.users());
    while (!Users.empty()) {
      const User *U = Users.pop_back_val();
      if (!Seen.insert(U).second)
        continue;
      if (auto *I = dyn_cast<Instruction>(U))
        reportUnsupported(*I->getFunction(), Message, I->getDebugLoc());
      else if (isa<GlobalValue>(U))
        M.getContext().diagnose(DiagnosticInfoGeneric(
            "in " + U->getName() + ": " + Message, DS_Error));
      else
        append_range(Users, U->users());
    }
  }
}

namespace {

/// Keeps the remark in which a pass says why it gave up.
class FailureListener : public DiagnosticHandler {
  const MachineFunction &MF;
  DiagnosticHandler *Outer;

public:
  std::string Message;
  DiagnosticLocation Where;

  FailureListener(const MachineFunction &MF, DiagnosticHandler *Outer)
      : MF(MF), Outer(Outer) {}

  bool handleDiagnostics(const DiagnosticInfo &DI) override {
    auto *Remark = dyn_cast<DiagnosticInfoOptimizationBase>(&DI);
    if (Remark && MF.getProperties().hasFailedISel() && Message.empty()) {
      Message = Remark->getMsg();
      Where = Remark->getLocation();
      return true;
    }
    return Outer && Outer->handleDiagnostics(DI);
  }

  /// Only then do the remarks have the operation. The outer handler still
  /// chooses which others the user sees.
  bool isMissedOptRemarkEnabled(StringRef) const override { return true; }
};

class StandIn : public MachineFunctionPass {
public:
  static char ID;

  StandIn() : MachineFunctionPass(ID) {}

  StringRef getPassName() const override { return "@ID@ Stand-In"; }

  bool runOnMachineFunction(MachineFunction &MF) override {
    // LLVM has emptied those that failed.
    if (!MF.empty())
      return false;
    MachineBasicBlock *MBB =
        MF.CreateMachineBasicBlock(&MF.getFunction().getEntryBlock());
    MF.push_back(MBB);
    const TargetInstrInfo &TII = *MF.getSubtarget().getInstrInfo();
    BuildMI(MBB, DebugLoc(), TII.get(@ID@::RETURN));
    return true;
  }
};

char StandIn::ID = 0;

} // namespace

bool llvm::@ID@::reportFailure(MachineFunction &MF,
                               function_ref<bool()> RunPass) {
  if (MF.getProperties().hasFailedISel())
    return RunPass();
  const Function &F = MF.getFunction();
  LLVMContext &Context = F.getContext();
  std::unique_ptr<DiagnosticHandler> Outer = Context.getDiagnosticHandler();
  auto Owned = std::make_unique<FailureListener>(MF, Outer.get());
  FailureListener &Listener = *Owned;
  Context.setDiagnosticHandler(std::move(Owned));
  bool Changed = RunPass();
  bool HasErrors = Listener.HasErrors;
  std::string Message = std::move(Listener.Message);
  DiagnosticLocation Where = Listener.Where;
  if (Outer && HasErrors)
    Outer->HasErrors = true;
  // LLVM does not say whether the filters were on. All handlers of Clang, LLD
  // and llc give the same messages with them.
  Context.setDiagnosticHandler(std::move(Outer), /*RespectFilters=*/true);

  // An error that is reported already explains the failure better.
  if (!MF.getProperties().hasFailedISel() || HasErrors)
    return Changed;
  StringRef Reason = Message;
  if (!Reason.starts_with("unable to ") && !Reason.starts_with("cannot select"))
    internalError(Message, F.getName());
  if (Reason.contains(": "))
    Reason = Reason.split(": ").second;
  reportUnsupported(F, "this operation is not supported: " + Reason, Where);
  return Changed;
}

FunctionPass *llvm::@ID@::createStandInPass() { return new StandIn(); }
