#include "clang/Basic/TargetInfo.h"
#include "clang/Basic/MacroBuilder.h"

using namespace clang;

namespace {
class DummyTargetInfo : public TargetInfo {
public:
  DummyTargetInfo(const llvm::Triple &Triple) : TargetInfo(Triple) {
    resetDataLayout();
  }

  void getTargetDefines(const LangOptions &,
                        MacroBuilder &Builder) const override {
    Builder.defineMacro("__@NAME@__");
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
};
} // namespace

namespace clang::targets {
std::unique_ptr<TargetInfo> create@ID@TargetInfo(const llvm::Triple &Triple,
                                                 const TargetOptions &) {
  return std::make_unique<DummyTargetInfo>(Triple);
}
} // namespace clang::targets
