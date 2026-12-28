#include "MCTargetDesc.h"
#include "Relocations.h"
#include "llvm/ADT/Twine.h"
#include "llvm/MC/MCELFObjectWriter.h"
#include "llvm/MC/MCFixup.h"
#include "llvm/MC/MCValue.h"
#include "llvm/TargetParser/VBTargetConstants.h"

using namespace llvm;
using namespace llvm::@ID@;

const RelocationInfo *llvm::@ID@::relocationFor(const MCFixup &Fixup,
                                                bool IsPCRel) {
  MCFixupKind Kind = Fixup.getKind();
  // A .reloc directive names any relocation.
  if (mc::isRelocRelocation(Kind))
    return relocationInfo(Kind - FirstLiteralRelocationKind);
  RelocationInfo::FormulaTy Formula =
      IsPCRel ? RelocationInfo::PCRelative : RelocationInfo::Absolute;
  if (Kind >= FirstTargetFixupKind) {
    const RelocationInfo *Info = relocationInfo(Kind - FirstTargetFixupKind);
    if (!Info)
      return nullptr;
    // An absolute field cannot hold a difference such as `a - b`.
    bool Matches =
        Info->Formula == Formula ||
        (Info->Formula == RelocationInfo::SameAsHighPart && !IsPCRel);
    return Matches ? Info : nullptr;
  }
  for (const RelocationInfo &Info : relocations::Table)
    if (Info.DataSize != 0 && Info.Formula == Formula &&
        Kind == MCFixup::getDataKindForSize(Info.DataSize))
      return &Info;
  return nullptr;
}

namespace {
class @ID@ELFObjectWriter : public MCELFObjectTargetWriter {
public:
  @ID@ELFObjectWriter()
      : MCELFObjectTargetWriter(/*Is64Bit=*/false, ELF::ELFOSABI_NONE,
                                VB::@ID@::EMachine, HasAddends) {}

  unsigned getRelocType(const MCFixup &Fixup, const MCValue &,
                        bool IsPCRel) const override {
    if (const RelocationInfo *Info = relocationFor(Fixup, IsPCRel))
      return Info->Type;
    reportError(Fixup.getLoc(), "no relocation for this expression");
    return 0;
  }

  // LLVM would otherwise replace some local symbols by their section and an
  // offset. The relocated bits may be too narrow for that offset, and
  // SameAsHighPart needs the symbol.
  bool needsRelocateWithSymbol(const MCValue &, unsigned) const override {
    return true;
  }
};
} // namespace

std::unique_ptr<MCObjectTargetWriter> llvm::create@ID@ELFObjectWriter() {
  return std::make_unique<@ID@ELFObjectWriter>();
}
