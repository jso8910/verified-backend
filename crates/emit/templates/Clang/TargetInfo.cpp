// C types and predefined macros.

#include "clang/Basic/MacroBuilder.h"
#include "clang/Basic/TargetInfo.h"
#include "llvm/ADT/APFloat.h"
#include <memory>
#include <tuple>

using namespace clang;

namespace {

/// The size and the alignment of a type.
std::pair<unsigned char, unsigned char> bits(unsigned Width, unsigned Align) {
  return {Width, Align};
}

class @ID@TargetInfo final : public TargetInfo {
public:
  explicit @ID@TargetInfo(const llvm::Triple &Triple) : TargetInfo(Triple) {
    // The byte order, the data layout and whether char is signed come from
    // Target.inc.
    resetDataLayout();
    std::tie(ShortWidth, ShortAlign) = bits(@SHORT@);
    std::tie(IntWidth, IntAlign) = bits(@INT@);
    std::tie(LongWidth, LongAlign) = bits(@LONG@);
    std::tie(LongLongWidth, LongLongAlign) = bits(@LONG_LONG@);
    std::tie(PointerWidth, PointerAlign) = bits(@POINTER@);
    std::tie(FloatWidth, FloatAlign) = bits(@FLOAT@);
    std::tie(DoubleWidth, DoubleAlign) = bits(@DOUBLE@);
    std::tie(LongDoubleWidth, LongDoubleAlign) = bits(@LONG_DOUBLE@);
    FloatFormat = &llvm::APFloat::IEEEsingle();
    DoubleFormat = &llvm::APFloat::IEEEdouble();
    LongDoubleFormat = LongDoubleWidth == 128 ? &llvm::APFloat::IEEEquad()
                                              : &llvm::APFloat::IEEEdouble();
    WCharType = @WCHAR@;
    SuitableAlign = DefaultAlignForAttributeAligned = @MAX_ALIGN@;

    SizeType = UnsignedInt;
    PtrDiffType = SignedInt;
    IntPtrType = SignedInt;
    IntMaxType = SignedLongLong;
    Int64Type = SignedLongLong;
    MaxAtomicPromoteWidth = 0;
    MaxAtomicInlineWidth = 0;
    TLSSupported = false;
    // Must agree with the data layout. Clang uses the size of an element, which
    // is too much if the ABI aligns `long long` to 4.
    VectorsAreElementAligned = true;
    MaxVectorAlign = @MAX_ALIGN@;
  }

  void getTargetDefines(const LangOptions &,
                        MacroBuilder &Builder) const override {
    Builder.defineMacro("__@NAME@__");
    Builder.defineMacro("__@NAME@");
    Builder.defineMacro("__ELF__");
  }

  llvm::SmallVector<Builtin::InfosShard> getTargetBuiltins() const override {
    return {};
  }

  BuiltinVaListKind getBuiltinVaListKind() const override {
    return VoidPtrBuiltinVaList;
  }

  ArrayRef<const char *> getGCCRegNames() const override { return {}; }
  ArrayRef<GCCRegAlias> getGCCRegAliases() const override { return {}; }

  bool validateAsmConstraint(const char *&, ConstraintInfo &) const override {
    return false;
  }

  std::string_view getClobbers() const override { return ""; }

  bool hasBitIntType() const override { return true; }

  // Otherwise variables of 8 bytes would need more alignment than the stack of
  // some ABIs has.
  bool allowsLargerPreferedTypeAlignment() const override { return false; }
};

} // namespace

namespace clang::targets {
std::unique_ptr<TargetInfo>
create@ID@TargetInfo(const llvm::Triple &Triple, const TargetOptions &) {
  return std::make_unique<@ID@TargetInfo>(Triple);
}
} // namespace clang::targets
