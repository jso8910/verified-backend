#ifndef LLVM_LIB_TARGET_@ID@_MCTARGETDESC_INSTPRINTER_H
#define LLVM_LIB_TARGET_@ID@_MCTARGETDESC_INSTPRINTER_H

#include "Forms.h"
#include "llvm/MC/MCInstPrinter.h"

namespace llvm {

/// Prints the text that Forms.h describes.
class @ID@InstPrinter : public MCInstPrinter {
public:
  using MCInstPrinter::MCInstPrinter;

  std::pair<const char *, uint64_t>
  getMnemonic(const MCInst &MI) const override;
  void printInst(const MCInst *MI, uint64_t Address, StringRef Annot,
                 const MCSubtargetInfo &STI, raw_ostream &OS) override;
  void printRegName(raw_ostream &OS, MCRegister Reg) override;
  bool applyTargetSpecificCLOption(StringRef Option) override;

private:
  void printOperand(const @ID@::FormOperand &Operand, const MCOperand &Value,
                    uint64_t Address, raw_ostream &OS);
  void printNumber(int64_t Number, raw_ostream &OS);
};

} // namespace llvm

#endif
