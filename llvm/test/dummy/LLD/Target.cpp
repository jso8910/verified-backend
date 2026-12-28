#include "Target.h"
#include "Symbols.h"
#include "llvm/TargetParser/VBTargetConstants.h"

using namespace llvm;
using namespace lld;
using namespace lld::elf;

namespace {
class DummyTarget final : public TargetInfo {
public:
  using TargetInfo::TargetInfo;

  uint32_t calcEFlags() const override { return 0x5a; }

  RelExpr getRelExpr(RelType type, const Symbol &s,
                     const uint8_t *loc) const override {
    switch (type) {
    case VB::@ID@::R_@ID@_NONE:
      return R_NONE;
    case VB::@ID@::R_@ID@_32:
      return R_ABS;
    default:
      Err(ctx) << getErrorLoc(ctx, loc) << "unknown relocation (" << type.v
               << ") against symbol " << &s;
      return R_NONE;
    }
  }

  void relocate(uint8_t *loc, const Relocation &rel,
                uint64_t val) const override {
    checkIntUInt(ctx, loc, val, 32, rel);
    support::endian::write32(loc, val, ctx.arg.endianness);
  }
};
} // namespace

namespace lld::elf {
void set@ID@TargetInfo(Ctx &ctx) { ctx.target.reset(new DummyTarget(ctx)); }
} // namespace lld::elf
