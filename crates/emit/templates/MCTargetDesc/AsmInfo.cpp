#include "AsmInfo.h"
#include "Forms.h"
#include "MCTargetDesc.h"
#include "llvm/MC/MCExpr.h"
#include "llvm/Support/raw_ostream.h"

using namespace llvm;

@ID@AsmInfo::@ID@AsmInfo(const Triple &, const MCTargetOptions &Options)
    : MCAsmInfoELF(Options) {
  IsLittleEndian = @ID@::DataOrder == endianness::little;
  CommentString = @ID@::CommentMarker;
  MinInstAlignment = @ID@::InstructionAlignment;
  MaxInstLength = @ID@::MaxInstructionSize;
  InternalSymbolPrefix = ".L";
  WeakRefDirective = "\t.weak\t";
  UsesELFSectionDirectiveForBSS = true;
}

void @ID@AsmInfo::printSpecifierExpr(raw_ostream &OS,
                                     const MCSpecifierExpr &Expr) const {
  // Specifier 0 stands for the expression without an operator.
  if (unsigned Specifier = Expr.getSpecifier()) {
    OS << @ID@::operators()[Specifier - 1] << '(';
    printExpr(OS, *Expr.getSubExpr());
    OS << ')';
  } else {
    printExpr(OS, *Expr.getSubExpr());
  }
}
