#include "Forms.h"
#include "InternalError.h"
#include "MCTargetDesc.h"
#include "Relocations.h"
#include "llvm/MC/MCCodeEmitter.h"
#include "llvm/MC/MCContext.h"
#include "llvm/MC/MCExpr.h"
#include "llvm/MC/MCFixup.h"
#include "llvm/MC/MCInst.h"
#include "llvm/Support/Casting.h"

using namespace llvm;
using namespace llvm::@ID@;

namespace {
class @ID@CodeEmitter : public MCCodeEmitter {
  MCContext &Ctx;

  std::optional<MCFixup> fixupFor(const Form &F, const FormOperand &Operand,
                                  const MCExpr *Expr) const;

public:
  @ID@CodeEmitter(MCContext &Ctx) : Ctx(Ctx) {}

  void encodeInstruction(const MCInst &MI, SmallVectorImpl<char> &Bytes,
                         SmallVectorImpl<MCFixup> &Fixups,
                         const MCSubtargetInfo &) const override;
};
} // namespace

/// Asks for the relocation that fills the operand's fields with an expression,
/// if there is one.
std::optional<MCFixup> @ID@CodeEmitter::fixupFor(const Form &F,
                                                 const FormOperand &Operand,
                                                 const MCExpr *Expr) const {
  unsigned Specifier = 0;
  if (const auto *WithOperator = dyn_cast<MCSpecifierExpr>(Expr)) {
    Specifier = WithOperator->getSpecifier();
    Expr = WithOperator->getSubExpr();
    // A number has no source location, which error messages need.
    if (isa<MCConstantExpr>(Expr))
      Expr = MCUnaryExpr::createPlus(Expr, Ctx, WithOperator->getLoc());
  }
  const FormRelocation *Found = Operand.relocationFor(Specifier);
  if (!Found) {
    if (Specifier != 0 || !Operand.WordBase)
      return std::nullopt;
    return MCFixup::create(0, Expr, FirstWordFixupKind + (&F - forms().data()),
                           /*PCRel=*/true);
  }
  // The fields hold the distance without the part that is always added.
  if (Operand.Kind == FormOperand::PCRelative && Operand.Parameter != 0)
    Expr = MCBinaryExpr::create(MCBinaryExpr::Sub, Expr,
                                MCConstantExpr::create(Operand.Parameter, Ctx),
                                Ctx, Expr->getLoc());
  bool IsPCRel =
      relocationInfo(Found->Type)->Formula == RelocationInfo::PCRelative;
  return MCFixup::create(0, Expr, FirstTargetFixupKind + Found->Type, IsPCRel);
}

void @ID@CodeEmitter::encodeInstruction(const MCInst &MI,
                                        SmallVectorImpl<char> &Bytes,
                                        SmallVectorImpl<MCFixup> &Fixups,
                                        const MCSubtargetInfo &) const {
  const Form *F = formOf(MI.getOpcode());
  if (!F)
    internalError("encoding a pseudo-instruction: " +
                  Twine(MI.getOpcode()));
  uint64_t Instruction = F->Bits;
  // The bits that a fixup fills in.
  uint64_t Unknown = 0;
  for (const FormOperand &Operand : F->Operands) {
    uint64_t Fields = Operand.insert(~uint64_t(0));
    const MCOperand &MO = MI.getOperand(Operand.position());
    if (MO.isExpr()) {
      if (std::optional<MCFixup> Fixup = fixupFor(*F, Operand, MO.getExpr()))
        Fixups.push_back(*Fixup);
      else
        Ctx.reportError(MI.getLoc(), Twine("no relocation for operand `") +
                                         Operand.Name + "' of " + F->Name);
      Unknown |= Fields;
      continue;
    }
    std::optional<int64_t> Value = Operand.valueOf(MO);
    std::optional<uint64_t> Raw = Value ? Operand.encode(*Value) : std::nullopt;
    bool IsTied = Operand.Result >= 0 && Operand.Input >= 0;
    if (!Raw ||
        (IsTied && MI.getOperand(Operand.Result).getReg() != MO.getReg())) {
      Ctx.reportError(MI.getLoc(), Twine("invalid operand `") + Operand.Name +
                                       "' of " + F->Name);
      Unknown |= Fields;
      continue;
    }
    Instruction = (Instruction & ~Fields) | Operand.insert(*Raw);
  }
  if (auto Problem = F->equalRegisters(Instruction, Unknown))
    Ctx.reportError(MI.getLoc(), Twine(F->Name) + ": " + *Problem);
  else if (!F->allows(Instruction, Unknown))
    Ctx.reportError(MI.getLoc(),
                    Twine("the operands of ") + F->Name + " have no encoding");
  uint8_t Encoded[MaxInstructionSize];
  writeBytes(Encoded, F->Size, InstructionOrder, Instruction);
  Bytes.append(Encoded, Encoded + F->Size);
}

MCCodeEmitter *llvm::create@ID@CodeEmitter(const MCInstrInfo &,
                                           MCContext &Ctx) {
  return new @ID@CodeEmitter(Ctx);
}
