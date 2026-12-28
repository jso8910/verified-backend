// Prints each 32-bit word as the instruction "word", followed by the name of
// the architecture. Also defines the few other machine-code classes that
// llvm-objdump and llvm-mc need.

#include "../TargetInfo/TargetInfo.h"
#include "llvm/MC/MCAsmInfoELF.h"
#include "llvm/MC/MCDisassembler/MCDisassembler.h"
#include "llvm/MC/MCInst.h"
#include "llvm/MC/MCInstPrinter.h"
#include "llvm/MC/MCInstrInfo.h"
#include "llvm/MC/MCRegisterInfo.h"
#include "llvm/MC/MCSubtargetInfo.h"
#include "llvm/MC/TargetRegistry.h"

using namespace llvm;

#define GET_REGINFO_ENUM
#define GET_REGINFO_MC_DESC
#include "@ID@GenRegisterInfo.inc"
#define GET_SUBTARGETINFO_MC_DESC
#include "@ID@GenSubtargetInfo.inc"

namespace {
class DummyDisassembler : public MCDisassembler {
public:
  using MCDisassembler::MCDisassembler;

  DecodeStatus getInstruction(MCInst &, uint64_t &Size, ArrayRef<uint8_t> Bytes,
                              uint64_t, raw_ostream &) const override {
    Size = 4;
    return Bytes.size() < 4 ? Fail : Success;
  }
};

class DummyInstPrinter : public MCInstPrinter {
public:
  using MCInstPrinter::MCInstPrinter;

  std::pair<const char *, uint64_t> getMnemonic(const MCInst &) const override {
    return {"word", 0};
  }
  void printInst(const MCInst *, uint64_t, StringRef,
                 const MCSubtargetInfo &STI, raw_ostream &OS) override {
    OS << "\tword " << STI.getTargetTriple().getArchName();
  }
};

class DummyAsmInfo : public MCAsmInfoELF {
public:
  DummyAsmInfo(const Triple &, const MCTargetOptions &Options)
      : MCAsmInfoELF(Options) {}
};
} // namespace

static MCRegisterInfo *createRegisterInfo(const Triple &) {
  auto *Info = new MCRegisterInfo();
  Init@ID@MCRegisterInfo(Info, @ID@::R0);
  return Info;
}

static MCSubtargetInfo *createSubtargetInfo(const Triple &TT, StringRef CPU,
                                            StringRef FS) {
  return create@ID@MCSubtargetInfoImpl(TT, CPU, CPU, FS);
}

extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@Disassembler() {
  Target &T = get@ID@Target();
  RegisterMCAsmInfo<DummyAsmInfo> AsmInfo(T);
  RegisterMCInstrInfo<MCInstrInfo> InstrInfo(T);
  TargetRegistry::RegisterMCRegInfo(T, createRegisterInfo);
  TargetRegistry::RegisterMCSubtargetInfo(T, createSubtargetInfo);
  TargetRegistry::RegisterMCInstPrinter(
      T,
      [](const Triple &, unsigned, const MCAsmInfo &AsmInfo,
         const MCInstrInfo &InstrInfo,
         const MCRegisterInfo &RegisterInfo) -> MCInstPrinter * {
        return new DummyInstPrinter(AsmInfo, InstrInfo, RegisterInfo);
      });
  TargetRegistry::RegisterMCDisassembler(
      T,
      [](const Target &, const MCSubtargetInfo &Subtarget,
         MCContext &Context) -> MCDisassembler * {
        return new DummyDisassembler(Subtarget, Context);
      });
}
