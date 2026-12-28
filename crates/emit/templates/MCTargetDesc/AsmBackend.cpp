#include "Forms.h"
#include "MCTargetDesc.h"
#include "Relocations.h"
#include "llvm/MC/MCAsmBackend.h"
#include "llvm/MC/MCAssembler.h"
#include "llvm/MC/MCContext.h"
#include "llvm/MC/MCELFObjectWriter.h"
#include "llvm/MC/MCFixup.h"
#include "llvm/MC/MCValue.h"
#include "llvm/Support/raw_ostream.h"

using namespace llvm;
using namespace llvm::@ID@;

namespace {
/// An instruction without effects.
constexpr uint8_t Nop[] = {@NOP@};

class @ID@AsmBackend : public MCAsmBackend {
  void store(const MCFragment &F, const MCFixup &Fixup,
             const RelocationInfo &Info, uint8_t *Data, int64_t Value,
             bool IsAddend);
  void storeWordDistance(const MCFixup &Fixup, uint8_t *Data, int64_t Distance);

public:
  @ID@AsmBackend() : MCAsmBackend(DataOrder) {}

  std::unique_ptr<MCObjectTargetWriter>
  createObjectTargetWriter() const override {
    return create@ID@ELFObjectWriter();
  }

  std::optional<MCFixupKind> getFixupKind(StringRef Name) const override;
  MCFixupKindInfo getFixupKindInfo(MCFixupKind Kind) const override;
  std::optional<bool> evaluateFixup(const MCFragment &F, MCFixup &Fixup,
                                    MCValue &Target, uint64_t &Value) override;
  void applyFixup(const MCFragment &F, const MCFixup &Fixup,
                  const MCValue &Target, uint8_t *Data, uint64_t Value,
                  bool IsResolved) override;
  bool writeNopData(raw_ostream &OS, uint64_t Count,
                    const MCSubtargetInfo *) const override;
};
} // namespace

std::optional<MCFixupKind> @ID@AsmBackend::getFixupKind(StringRef Name) const {
  for (const RelocationInfo &Info : relocations::Table)
    if (Name == Info.Name)
      return FirstLiteralRelocationKind + Info.Type;
  return std::nullopt;
}

MCFixupKindInfo @ID@AsmBackend::getFixupKindInfo(MCFixupKind Kind) const {
  if (Kind < FirstTargetFixupKind)
    return MCAsmBackend::getFixupKindInfo(Kind);
  if (Kind >= FirstWordFixupKind)
    return {"distance to a word", 0, 0, 0};
  // LLVM uses the position and size only to mark the bits in comments, and
  // assumes that they are contiguous. Without a size it marks none.
  return {relocationInfo(Kind - FirstTargetFixupKind)->Name, 0, 0, 0};
}

std::optional<bool> @ID@AsmBackend::evaluateFixup(const MCFragment &,
                                                  MCFixup &Fixup,
                                                  MCValue &Target, uint64_t &) {
  bool IsDifference = Target.getSubSym();
  if (Fixup.isPCRel() && IsDifference) {
    getContext().reportError(Fixup.getLoc(),
                             "a label cannot be a difference of symbols");
    return true;
  }
  // A low part takes its value from the relocation of a high part. So the
  // linker needs the high part, even if the assembler could calculate it.
  const RelocationInfo *Info = relocationFor(Fixup, Fixup.isPCRel());
  bool IsPaired = any_of(relocations::Table, [](const RelocationInfo &Other) {
    return Other.Formula == RelocationInfo::SameAsHighPart;
  });
  if (Info && Info->isHighPart() && IsPaired && Target.getAddSym())
    return false;
  return std::nullopt;
}

/// Puts a value or an addend into the relocated bits.
void @ID@AsmBackend::store(const MCFragment &F, const MCFixup &Fixup,
                           const RelocationInfo &Info, uint8_t *Data,
                           int64_t Value, bool IsAddend) {
  auto Fail = [&](const Twine &Problem) {
    getContext().reportError(Fixup.getLoc(), Twine(Info.Name) + Problem);
  };
  // A .reloc directive can name any place in the fragment, but Data has only
  // the bytes before the padding or the part that LLVM may resize.
  uint64_t Size =
      mc::isRelocRelocation(Fixup.getKind()) ? F.getFixedSize() : F.getSize();
  if (Fixup.getOffset() + Info.size() > Size)
    return Fail(" reaches beyond the code that it belongs to");
  switch (Info.apply(Value, Data)) {
  case RelocationInfo::OutOfRange:
    return Fail(" out of range: " + Twine(Value) + " is not in [" +
                Twine(Info.Min) + ", " + Twine(Info.Max) + "]");
  case RelocationInfo::Misaligned:
    return Fail(" misaligned: " + Twine(Value) + " is not a multiple of " +
                Twine(Info.Alignment));
  case RelocationInfo::Applied:
    // The linker must get the same addend back.
    if (IsAddend && uint32_t(Info.readAddend(Data)) != uint32_t(Value))
      return Fail(" cannot store the addend " + Twine(Value));
  }
}

void @ID@AsmBackend::storeWordDistance(const MCFixup &Fixup, uint8_t *Data,
                                       int64_t Distance) {
  const Form &F = forms()[Fixup.getKind() - FirstWordFixupKind];
  const FormOperand &Operand = *wordOperand(F);
  std::optional<uint64_t> Raw = Operand.encodeWord(Distance);
  if (!Raw) {
    getContext().reportError(Fixup.getLoc(), Twine(F.Name) +
                                                 " cannot reach a word at " +
                                                 Twine(Distance) + " bytes");
    return;
  }
  uint64_t Instruction = readBytes(Data, F.Size, InstructionOrder);
  Instruction &= ~Operand.insert(~uint64_t(0));
  writeBytes(Data, F.Size, InstructionOrder,
             Instruction | Operand.insert(*Raw));
}

void @ID@AsmBackend::applyFixup(const MCFragment &F, const MCFixup &Fixup,
                                const MCValue &Target, uint8_t *Data,
                                uint64_t Value, bool IsResolved) {
  // The code emitter removes the operator around a whole operand.
  if (Target.getSpecifier()) {
    getContext().reportError(
        Fixup.getLoc(), "a relocation operator must enclose a whole operand");
    return;
  }
  bool IsPCRel = Fixup.isPCRel() || Target.getSubSym();
  const RelocationInfo *Info = relocationFor(Fixup, IsPCRel);
  if (Info && Info->Formula == RelocationInfo::SameAsHighPart &&
      (!Target.getAddSym() || Target.getConstant() != 0)) {
    getContext().reportError(Fixup.getLoc(),
                             Twine(Info->Name) +
                                 " needs the label of an instruction");
    return;
  }
  maybeAddReloc(F, Fixup, Target, Value, IsResolved);
  if (!IsResolved) {
    // The object writer reports a missing relocation. With HasAddends, the
    // relocation record holds the addend.
    if (Info && !HasAddends)
      store(F, Fixup, *Info, Data, Value, /*IsAddend=*/true);
    return;
  }
  if (Fixup.getKind() >= FirstWordFixupKind) {
    storeWordDistance(Fixup, Data, Value);
    return;
  }
  if (Fixup.getKind() >= FirstTargetFixupKind) {
    store(F, Fixup, *Info, Data, Value, /*IsAddend=*/false);
    return;
  }
  // Plain data needs no relocation once its value is known.
  unsigned Bits = MCAsmBackend::getFixupKindInfo(Fixup.getKind()).TargetSize;
  if (!isIntN(Bits, Value) && !isUIntN(Bits, Value))
    getContext().reportError(Fixup.getLoc(), "the value does not fit in " +
                                                 Twine(Bits) + " bits");
  writeBytes(Data, Bits / 8, DataOrder, Value);
}

bool @ID@AsmBackend::writeNopData(raw_ostream &OS, uint64_t Count,
                                  const MCSubtargetInfo *) const {
  // Data can leave a rest that ends where an instruction may start. Nothing
  // executes it. Any other rest would need a shorter instruction.
  uint64_t Rest = Count % sizeof(Nop);
  if (Rest != 0 && Rest % InstructionAlignment == 0)
    getContext().reportError(SMLoc(), "no instructions can fill a gap of " +
                                          Twine(Count) +
                                          " bytes for alignment");
  OS.write_zeros(Rest);
  for (uint64_t I = 0; I != Count / sizeof(Nop); ++I)
    OS.write(reinterpret_cast<const char *>(Nop), sizeof(Nop));
  return true;
}

MCAsmBackend *llvm::create@ID@AsmBackend(const Target &,
                                         const MCSubtargetInfo &,
                                         const MCRegisterInfo &,
                                         const MCTargetOptions &) {
  return new @ID@AsmBackend();
}
