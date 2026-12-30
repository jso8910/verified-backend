// Turns C arguments and results into LLVM IR. Together with the backend's call
// lowering this places them as `Abi::assign` in the crate `isa-abi` does.
//
// A structure that is not passed by pointer becomes an array of i32, or of i64
// if it is aligned to 8 bytes. Clang copies its bytes in memory order. The
// backend places the words, and knows from the array that they belong together.
// A large one stays in memory, as a `byval` argument, and the backend copies
// its words to the same places. As an array it would take too long, because
// LLVM's optimizer copies the whole array for each of its words.
//
// This file also refuses vectors of `_Bool`.

#include "ABIInfoImpl.h"
#include "CodeGenModule.h"
#include "TargetInfo.h"
#include "clang/AST/ASTConsumer.h"
#include "clang/Frontend/CompilerInstance.h"
#include "clang/Frontend/FrontendAction.h"
#include "clang/Frontend/FrontendPluginRegistry.h"
#include "llvm/Support/MathExtras.h"
#include "llvm/TargetParser/VBTargetConstants.h"
#include <algorithm>
#include <cstdint>
#include <memory>
#include <optional>

using namespace clang;
using namespace clang::CodeGen;

namespace {

/// The fields of isa_abi::call::CallingConvention, in bytes.
struct ABIRules {
  unsigned NumArgRegs;
  /// Whether named arguments aligned to 8 bytes start in an even register.
  bool EvenRegisters;
  std::optional<uint64_t> ByReferenceAbove;
  bool AggregatesByReference;
  bool SpilledAggregatesByReference;
  unsigned MaxStackArgAlign;
  unsigned MaxDirectScalar;
  unsigned MaxDirectAggregate;
};

constexpr unsigned WordBytes = 4;
/// The largest structure in bytes that becomes an array, as in LLVM's own
/// target for ARM.
constexpr unsigned MaxArrayBytes = 64;

constexpr ABIRules Rules = {
    @REGISTERS@,
    @EVEN_REGISTERS@,
    @BY_REFERENCE_ABOVE@,
    @AGGREGATES_BY_REFERENCE@,
    @SPILLED_AGGREGATES_BY_REFERENCE@,
    @MAX_STACK_ALIGNMENT@,
    @MAX_DIRECT_SCALAR@,
    @MAX_DIRECT_AGGREGATE@,
};

class @ID@ABIInfo final : public ABIInfo {
public:
  explicit @ID@ABIInfo(CodeGenTypes &CGT) : ABIInfo(CGT) {}

  /// Clang would store a vector with 3 elements as one with 4. Here nothing has
  /// to follow it in memory, because vectors are aligned like their elements.
  llvm::FixedVectorType *
  getOptimalVectorMemoryType(llvm::FixedVectorType *Ty,
                             const LangOptions &) const override {
    return Ty;
  }

  void computeInfo(CGFunctionInfo &FI) const override {
    if (!getCXXABI().classifyReturnType(FI))
      FI.getReturnInfo() = classifyReturnType(FI.getReturnType());

    unsigned NextReg = 0;
    if (FI.getReturnInfo().isIndirect())
      takeRegisters(NextReg);

    unsigned NumFixedArgs = FI.getNumRequiredArgs();
    unsigned ArgIndex = 0;
    for (auto &Arg : FI.arguments()) {
      bool IsVariadic = ArgIndex >= NumFixedArgs;
      Arg.info = classifyArgumentType(Arg.type, IsVariadic, NextReg);
      ++ArgIndex;
    }
  }

  RValue EmitVAArg(CodeGenFunction &CGF, Address VAListAddr, QualType Ty,
                   AggValueSlot Slot) const override {
    // Callers do not see the alignment that a typedef adds.
    Ty = getContext().getCanonicalType(Ty);
    auto TInfo = getContext().getTypeInfoInChars(Ty);
    uint64_t SizeBytes = TInfo.Width.getQuantity();
    if (isAggregateTypeForABI(Ty) && SizeBytes == 0)
      return Slot.asRValue();

    bool IsIndirect =
        getRecordArgABI(Ty, getCXXABI()) != CGCXXABI::RAA_Default ||
        isPassedByReference(Ty, SizeBytes, /*IsVariadic=*/true);
    // Cap direct stack-slot alignment at MaxStackArgAlign, while keeping the
    // natural pointee alignment for indirect values.
    CharUnits MaxAlign = CharUnits::fromQuantity(Rules.MaxStackArgAlign);
    if (!IsIndirect && TInfo.Align > MaxAlign)
      TInfo.Align = MaxAlign;
    return emitVoidPtrVAArg(
        CGF, VAListAddr, Ty, IsIndirect, TInfo,
        CharUnits::fromQuantity(WordBytes),
        /*AllowHigherAlign=*/Rules.MaxStackArgAlign > WordBytes, Slot);
  }

private:
  /// Counts the registers that a named argument takes. Only aggregates with
  /// Rules.SpilledAggregatesByReference depend on it, so variadic arguments,
  /// which come last, do not matter.
  void takeRegisters(unsigned &NextReg, uint64_t SizeBytes = WordBytes,
                     uint64_t AlignBytes = WordBytes) const {
    if (Rules.EvenRegisters && AlignBytes > WordBytes)
      NextReg = llvm::alignTo(NextReg, 2);
    uint64_t Words = llvm::divideCeil(SizeBytes, WordBytes);
    NextReg = std::min<uint64_t>(NextReg + Words, Rules.NumArgRegs);
  }

  bool isPassedByReference(QualType Ty, uint64_t SizeBytes,
                           bool IsVariadic) const {
    // A variadic callee cannot know which registers its caller had left, so it
    // assumes that no aggregate fit.
    if (isAggregateTypeForABI(Ty) &&
        (Rules.AggregatesByReference ||
         (Rules.SpilledAggregatesByReference && IsVariadic)))
      return true;
    return Rules.ByReferenceAbove && SizeBytes > *Rules.ByReferenceAbove;
  }

  ABIArgInfo getIndirect(QualType Ty, llvm::Type *Padding = nullptr) const {
    return getNaturalAlignIndirect(Ty, getDataLayout().getAllocaAddrSpace(),
                                   /*ByVal=*/false, /*Realign=*/false, Padding);
  }

  /// Leaves a large structure in memory. The backend copies it for the callee.
  ABIArgInfo getInMemory(uint64_t AlignBytes) const {
    uint64_t MaxAlign = std::max(Rules.MaxStackArgAlign, WordBytes);
    uint64_t ArgAlign = std::clamp<uint64_t>(AlignBytes, WordBytes, MaxAlign);
    return ABIArgInfo::getIndirect(CharUnits::fromQuantity(ArgAlign),
                                   getDataLayout().getAllocaAddrSpace(),
                                   /*ByVal=*/true,
                                   /*Realign=*/AlignBytes > ArgAlign);
  }

  ABIArgInfo classifyDirectScalar(QualType Ty) const {
    if (const auto *ED = Ty->getAsEnumDecl())
      Ty = ED->getIntegerType();
    return isPromotableIntegerTypeForABI(Ty) ? ABIArgInfo::getExtend(Ty)
                                             : ABIArgInfo::getDirect();
  }

  ABIArgInfo coerceAggregate(uint64_t SizeBytes, bool AlignTo8) const {
    uint64_t ElemBytes = AlignTo8 ? 8U : WordBytes;
    llvm::Type *ElemTy = AlignTo8 ? llvm::Type::getInt64Ty(getVMContext())
                                  : llvm::Type::getInt32Ty(getVMContext());
    uint64_t Count = llvm::divideCeil(SizeBytes, ElemBytes);
    return ABIArgInfo::getDirect(llvm::ArrayType::get(ElemTy, Count));
  }

  ABIArgInfo classifyReturnType(QualType RetTy) const {
    if (RetTy->isVoidType())
      return ABIArgInfo::getIgnore();

    if (getRecordArgABI(RetTy, getCXXABI()))
      return getIndirect(RetTy);

    uint64_t SizeBytes = getContext().getTypeSizeInChars(RetTy).getQuantity();
    if (isAggregateTypeForABI(RetTy)) {
      if (SizeBytes == 0)
        return ABIArgInfo::getIgnore();
      if (SizeBytes <= Rules.MaxDirectAggregate)
        return coerceAggregate(SizeBytes, /*AlignTo8=*/false);
      return getIndirect(RetTy);
    }

    if (SizeBytes > Rules.MaxDirectScalar)
      return getIndirect(RetTy);
    return classifyDirectScalar(RetTy);
  }

  ABIArgInfo classifyArgumentType(QualType Ty, bool IsVariadic,
                                  unsigned &NextReg) const {
    Ty = useFirstFieldIfTransparentUnion(Ty);

    if (getRecordArgABI(Ty, getCXXABI())) {
      takeRegisters(NextReg);
      return getIndirect(Ty);
    }

    auto TInfo = getContext().getTypeInfoInChars(Ty);
    uint64_t SizeBytes = TInfo.Width.getQuantity();
    uint64_t AlignBytes = TInfo.Align.getQuantity();

    if (isAggregateTypeForABI(Ty) && SizeBytes == 0)
      return ABIArgInfo::getIgnore();

    if (isPassedByReference(Ty, SizeBytes, IsVariadic)) {
      takeRegisters(NextReg);
      return getIndirect(Ty);
    }
    unsigned Free = Rules.NumArgRegs - NextReg;
    if (Rules.SpilledAggregatesByReference && isAggregateTypeForABI(Ty) &&
        SizeBytes > Free * WordBytes) {
      // The pointer goes on the stack, and so do all later arguments. Fill the
      // registers so that the backend does that.
      NextReg = Rules.NumArgRegs;
      llvm::Type *Word = llvm::Type::getInt32Ty(getVMContext());
      return getIndirect(Ty, Free ? llvm::ArrayType::get(Word, Free) : nullptr);
    }

    takeRegisters(NextReg, SizeBytes, AlignBytes);

    if (isAggregateTypeForABI(Ty)) {
      if (SizeBytes > MaxArrayBytes)
        return getInMemory(AlignBytes);
      return coerceAggregate(SizeBytes, /*AlignTo8=*/AlignBytes >= 8);
    }

    return classifyDirectScalar(Ty);
  }
};

/// Refuses vectors of `_Bool`, also if nothing uses the type. Eight elements
/// share a byte in memory, and Clang and LLVM disagree about the size of some.
class @ID@VectorCheck final : public ASTConsumer {
  CompilerInstance &CI;
  size_t Checked = 0;

public:
  explicit @ID@VectorCheck(CompilerInstance &CI) : CI(CI) {}

  /// Runs before Clang makes code for the declaration, which stops at errors.
  bool HandleTopLevelDecl(DeclGroupRef Group) override {
    // Clang keeps every type that the program has used so far, in this order.
    const auto &Types = CI.getASTContext().getTypes();
    for (; Checked < Types.size(); ++Checked) {
      if (!Types[Checked]->isExtVectorBoolType())
        continue;
      DiagnosticsEngine &Diags = CI.getDiagnostics();
      Diags.Report((*Group.begin())->getBeginLoc(),
                   Diags.getCustomDiagID(DiagnosticsEngine::Error,
                                         "vectors of _Bool are not supported"));
    }
    return true;
  }
};

/// Tells Clang to run the check.
class @ID@VectorCheckAction final : public PluginASTAction {
  std::unique_ptr<ASTConsumer> CreateASTConsumer(CompilerInstance &CI,
                                                 StringRef) override {
    return std::make_unique<@ID@VectorCheck>(CI);
  }
  /// Whether to run at all. Other targets in this Clang can have such vectors.
  bool ParseArgs(const CompilerInstance &CI,
                 const std::vector<std::string> &) override {
    return CI.getTarget().getTriple().getArch() == llvm::VB::@ID@::Arch;
  }
  ActionType getActionType() override { return AddBeforeMainAction; }
};

FrontendPluginRegistry::Add<@ID@VectorCheckAction>
    RegisterVectorCheck("@ID@-vector-check", "refuse vectors of _Bool");

} // namespace

namespace clang::CodeGen {
std::unique_ptr<TargetCodeGenInfo>
create@ID@TargetCodeGenInfo(CodeGenModule &CGM) {
  return std::make_unique<TargetCodeGenInfo>(
      std::make_unique<@ID@ABIInfo>(CGM.getTypes()));
}
} // namespace clang::CodeGen
