#include "InstPrinter.h"
#include "InternalError.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/MC/MCAsmInfo.h"
#include "llvm/MC/MCInst.h"

using namespace llvm;
using namespace llvm::@ID@;

std::pair<const char *, uint64_t>
@ID@InstPrinter::getMnemonic(const MCInst &MI) const {
  const Form *F = formOf(MI.getOpcode());
  if (!F)
    return {nullptr, 0};
  // The text of every form starts with its mnemonic. LLVM only checks that the
  // number is not 0, and TableGen's printers keep bits of the operands there.
  return {F->Text.front().Literal, 1};
}

/// Whether the alias can spell this instruction.
static bool applies(const FormAlias &Alias, const Form &F, const MCInst &MI) {
  if (&forms()[Alias.Target] != &F)
    return false;
  auto ValueOf = [&](unsigned Index) {
    const FormOperand &Operand = F.Operands[Index];
    return Operand.valueOf(MI.getOperand(Operand.position()));
  };
  for (auto [Index, Wanted] : enumerate(Alias.Operands)) {
    std::optional<int64_t> Value = ValueOf(Index);
    switch (Wanted.Kind) {
    case AliasOperand::Value:
      if (Value != Wanted.Number)
        return false;
      break;
    case AliasOperand::Several:
      if (!Value || popcount(uint64_t(*Value)) < 2)
        return false;
      [[fallthrough]];
    case AliasOperand::SameAs:
      // An expression has no value, so it differs from every other operand.
      if (Wanted.Number != int64_t(Index) &&
          (!Value || Value != ValueOf(Wanted.Number)))
        return false;
      break;
    }
  }
  return true;
}

void @ID@InstPrinter::printInst(const MCInst *MI, uint64_t Address,
                                StringRef Annot, const MCSubtargetInfo &,
                                raw_ostream &OS) {
  const Form *F = formOf(MI->getOpcode());
  if (!F)
    internalError("printing a pseudo-instruction: " +
                  Twine(getOpcodeName(MI->getOpcode())));
  const FormAlias *Alias = find_if(aliases(), [&](const FormAlias &A) {
    return A.Preferred && PrintAliases && applies(A, *F, *MI);
  });
  OS << '\t';
  for (const FormToken &Token :
       Alias == aliases().end() ? F->Text : Alias->Text) {
    if (Token.Literal) {
      OS << Token.Literal;
      continue;
    }
    const FormOperand &Operand = F->Operands[Token.Operand];
    printOperand(Operand, MI->getOperand(Operand.position()), Address, OS);
  }
  printAnnotation(OS, Annot);
}

void @ID@InstPrinter::printRegName(raw_ostream &OS, MCRegister Reg) {
  // The first name is the one to print.
  const auto *Found = find_if(registerNames(), [&](const RegisterName &Name) {
    return MCRegister(Name.Register) == Reg;
  });
  assert(Found != registerNames().end() && "register without a name");
  markup(OS, Markup::Register) << RegisterPrefix << Found->Name;
}

bool @ID@InstPrinter::applyTargetSpecificCLOption(StringRef Option) {
  if (Option != "no-aliases")
    return false;
  PrintAliases = false;
  return true;
}

void @ID@InstPrinter::printNumber(int64_t Number, raw_ostream &OS) {
  WithMarkup M = markup(OS, Markup::Immediate);
  OS << ImmediatePrefix;
  if (Number == NegativeZero)
    OS << "-0";
  else
    OS << formatImm(Number);
}

void @ID@InstPrinter::printOperand(const FormOperand &Operand,
                                   const MCOperand &Value, uint64_t Address,
                                   raw_ostream &OS) {
  if (Value.isReg()) {
    printRegName(OS, Value.getReg());
    return;
  }
  if (Value.isExpr()) {
    MAI.printExpr(OS, *Value.getExpr());
    return;
  }
  int64_t Number = Value.getImm();
  switch (Operand.Kind) {
  case FormOperand::Names:
    for (const FormName &Name : Operand.Texts)
      if (Name.Value == Number)
        OS << Name.Text;
    return;
  case FormOperand::RegisterList: {
    ListSeparator Separator;
    for (const FormRegister &Register : Operand.Registers)
      if (Number >> Register.Value & 1) {
        OS << Separator;
        printRegName(OS, Register.Register);
      }
    return;
  }
  case FormOperand::ExplicitRotation: {
    auto [Rotation, Unrotated] = Operand.split(Number);
    printNumber(Unrotated, OS);
    OS << ", ";
    printNumber(Rotation * Operand.Parameter, OS);
    return;
  }
  case FormOperand::PCRelative:
    if (PrintBranchImmAsAddress)
      markup(OS, Markup::Target)
          << formatHex(uint64_t(uint32_t(Address + Number)));
    else
      printNumber(Number, OS);
    return;
  default:
    printNumber(Number, OS);
    return;
  }
}
