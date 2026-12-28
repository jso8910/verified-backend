#include "ABIInfoImpl.h"
#include "CodeGenModule.h"
#include "TargetInfo.h"

using namespace clang;
using namespace clang::CodeGen;

namespace {
// Marks every argument "inreg", which Clang's default ABI never does.
class DummyABIInfo : public DefaultABIInfo {
public:
  using DefaultABIInfo::DefaultABIInfo;

  void computeInfo(CGFunctionInfo &FI) const override {
    FI.getReturnInfo() = classifyReturnType(FI.getReturnType());
    for (auto &Argument : FI.arguments())
      Argument.info = ABIArgInfo::getDirectInReg();
  }
};
} // namespace

namespace clang::CodeGen {
std::unique_ptr<TargetCodeGenInfo>
create@ID@TargetCodeGenInfo(CodeGenModule &CGM) {
  return std::make_unique<TargetCodeGenInfo>(
      std::make_unique<DummyABIInfo>(CGM.getTypes()));
}
} // namespace clang::CodeGen
