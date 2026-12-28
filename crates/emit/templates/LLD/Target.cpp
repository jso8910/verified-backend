#include "Target.h"
#include "../MCTargetDesc/Relocations.h"
#include "InputFiles.h"
#include "InputSection.h"
#include "Symbols.h"
#include "llvm/ADT/DenseMap.h"

using namespace llvm;
using namespace lld;
using namespace lld::elf;
using llvm::@ID@::RelocationInfo;
using llvm::@ID@::relocationInfo;

namespace {
class @ID@Target final : public TargetInfo {
  void resolveHighParts(InputSection &sec);

public:
  using TargetInfo::TargetInfo;

  uint32_t calcEFlags() const override;
  RelExpr getRelExpr(RelType type, const Symbol &s,
                     const uint8_t *loc) const override;
  int64_t getImplicitAddend(const uint8_t *buf, RelType type) const override;
  void finalizeRelocScan() override;
  void relocate(uint8_t *loc, const Relocation &rel,
                uint64_t val) const override;
};
} // namespace

template <class ELFT> static uint32_t getEFlags(InputFile *file) {
  return cast<ObjFile<ELFT>>(file)->getObj().getHeader().e_flags;
}

uint32_t @ID@Target::calcEFlags() const {
  for (InputFile *file : ctx.objectFiles) {
    uint32_t flags = ctx.arg.isLE ? getEFlags<object::ELF32LE>(file)
                                  : getEFlags<object::ELF32BE>(file);
    if (flags != llvm::@ID@::EFlags)
      Err(ctx) << file << ": e_flags 0x" << utohexstr(flags)
               << " belong to another ABI, expected 0x"
               << utohexstr(llvm::@ID@::EFlags);
  }
  return llvm::@ID@::EFlags;
}

RelExpr @ID@Target::getRelExpr(RelType type, const Symbol &s,
                               const uint8_t *loc) const {
  const RelocationInfo *info = relocationInfo(type.v);
  if (!info) {
    // The ELF number 0 means "none" for every machine.
    if (type.v != 0)
      Err(ctx) << getErrorLoc(ctx, loc) << "unknown relocation (" << type.v
               << ") against symbol " << &s;
    return R_NONE;
  }
  switch (info->Formula) {
  case RelocationInfo::Absolute:
    return R_ABS;
  case RelocationInfo::PCRelative:
    return R_PC;
  case RelocationInfo::SameAsHighPart:
    // LLD's name for this formula. finalizeRelocScan replaces it, because LLD's
    // own code for it knows only RISC-V's relocations.
    return RE_RISCV_PC_INDIRECT;
  }
  llvm_unreachable("covered switch");
}

int64_t @ID@Target::getImplicitAddend(const uint8_t *buf, RelType type) const {
  // getRelExpr reports unknown relocations.
  const RelocationInfo *info = relocationInfo(type.v);
  return info ? info->readAddend(buf) : 0;
}

// Turns each low part into the formula of its high part, moved to the place of
// the low part. The distance between the two is fixed, since they are in one
// section.
void @ID@Target::resolveHighParts(InputSection &sec) {
  auto isLowPart = [](const Relocation &rel) {
    return rel.expr == RE_RISCV_PC_INDIRECT;
  };
  if (none_of(sec.relocs(), isLowPart))
    return;
  // Null if an instruction has several.
  DenseMap<uint64_t, const Relocation *> highParts;
  for (const Relocation &rel : sec.relocs())
    if (!isLowPart(rel) && !highParts.try_emplace(rel.offset, &rel).second)
      highParts[rel.offset] = nullptr;
  for (Relocation &rel : sec.relocs()) {
    if (!isLowPart(rel))
      continue;
    const auto *label = dyn_cast<Defined>(rel.sym);
    const Relocation *high = nullptr;
    if (label && label->section == &sec && rel.addend == 0)
      high = highParts.lookup(label->value);
    if (!high) {
      Err(ctx) << sec.getLocation(rel.offset) << ": " << rel.type
               << " must name an instruction with one high part in the same "
                  "section, not "
               << rel.sym;
      continue;
    }
    rel.expr = high->expr;
    rel.sym = high->sym;
    rel.addend = high->addend;
    if (high->expr == R_PC)
      rel.addend += rel.offset - high->offset;
  }
}

void @ID@Target::finalizeRelocScan() {
  for (InputSectionBase *sec : ctx.inputSections)
    if (auto *input = dyn_cast<InputSection>(sec))
      resolveHighParts(*input);
}

void @ID@Target::relocate(uint8_t *loc, const Relocation &rel,
                          uint64_t val) const {
  const RelocationInfo *info = relocationInfo(rel.type.v);
  // Sections that are not loaded skip finalizeRelocScan.
  if (!info || (info->Formula == RelocationInfo::SameAsHighPart &&
                rel.expr != R_ABS && rel.expr != R_PC)) {
    Err(ctx) << getErrorLoc(ctx, loc) << rel.type << " is not supported here";
    return;
  }
  RelocationInfo::ResultTy result = info->apply(val, loc);
  // An undefined weak symbol has the address 0, which a branch may not reach.
  // Correct code tests the address and never takes the branch, so it can go to
  // itself instead.
  if (result == RelocationInfo::OutOfRange && rel.expr == R_PC && rel.sym &&
      rel.sym->isUndefined())
    result = info->apply(rel.addend, loc);
  switch (result) {
  case RelocationInfo::Applied:
    return;
  case RelocationInfo::OutOfRange:
    reportRangeError(ctx, loc, rel, Twine(int64_t(val)), info->Min, info->Max);
    return;
  case RelocationInfo::Misaligned:
    checkAlignment(ctx, loc, val, info->Alignment, rel);
    return;
  }
}

namespace lld::elf {
void set@ID@TargetInfo(Ctx &ctx) { ctx.target.reset(new @ID@Target(ctx)); }
} // namespace lld::elf
