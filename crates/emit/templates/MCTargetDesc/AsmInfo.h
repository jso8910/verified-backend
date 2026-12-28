#ifndef LLVM_LIB_TARGET_@ID@_MCTARGETDESC_ASMINFO_H
#define LLVM_LIB_TARGET_@ID@_MCTARGETDESC_ASMINFO_H

#include "llvm/MC/MCAsmInfoELF.h"

namespace llvm {
class Triple;

class @ID@AsmInfo : public MCAsmInfoELF {
public:
  @ID@AsmInfo(const Triple &, const MCTargetOptions &Options);

  void printSpecifierExpr(raw_ostream &OS,
                          const MCSpecifierExpr &Expr) const override;
};

} // namespace llvm

#endif
