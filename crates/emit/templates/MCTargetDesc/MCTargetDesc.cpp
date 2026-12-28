#include "MCTargetDesc.h"
#include "../TargetInfo/TargetInfo.h"
#include "AsmInfo.h"
#include "Forms.h"
#include "InstPrinter.h"
#include "Relocations.h"
#include "llvm/MC/MCAsmBackend.h"
#include "llvm/MC/MCCodeEmitter.h"
#include "llvm/MC/MCContext.h"
#include "llvm/MC/MCELFObjectWriter.h"
#include "llvm/MC/MCELFStreamer.h"
#include "llvm/MC/MCInstrInfo.h"
#include "llvm/MC/MCRegisterInfo.h"
#include "llvm/MC/MCSubtargetInfo.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/Compiler.h"

using namespace llvm;
using namespace llvm::@ID@;

#define GET_INSTRINFO_MC_DESC
#include "@ID@GenInstrInfo.inc"

#define GET_SUBTARGETINFO_MC_DESC
#include "@ID@GenSubtargetInfo.inc"

#define GET_REGINFO_MC_DESC
#include "@ID@GenRegisterInfo.inc"

static MCInstrInfo *createInstrInfo() {
  auto *Info = new MCInstrInfo();
  Init@ID@MCInstrInfo(Info);
  return Info;
}

static MCRegisterInfo *createRegisterInfo(const Triple &) {
  auto *Info = new MCRegisterInfo();
  // NoRegister stands for a return address on the stack and for a program
  // counter that no operand can name.
  Init@ID@MCRegisterInfo(Info, /*RA=*/@RETURN_ADDRESS@,
                         /*DwarfFlavour=*/0,
                         /*EHFlavour=*/0, /*PC=*/@PROGRAM_COUNTER@);
  return Info;
}

static MCSubtargetInfo *createSubtargetInfo(const Triple &TT, StringRef CPU,
                                            StringRef Features) {
  if (CPU.empty())
    CPU = "generic";
  return create@ID@MCSubtargetInfoImpl(TT, CPU, /*TuneCPU=*/CPU, Features);
}

static MCInstPrinter *createInstPrinter(const Triple &, unsigned,
                                        const MCAsmInfo &AsmInfo,
                                        const MCInstrInfo &InstrInfo,
                                        const MCRegisterInfo &RegisterInfo) {
  return new @ID@InstPrinter(AsmInfo, InstrInfo, RegisterInfo);
}

namespace {
class @ID@ELFStreamer : public MCELFStreamer {
public:
  using MCELFStreamer::MCELFStreamer;

  // The ABI does not define the DWARF numbers of registers yet.
  void emitCFIStartProcImpl(MCDwarfFrameInfo &Frame) override {
    getContext().reportError(getStartTokLoc(),
                             "call frame information is not supported");
    // LLVM prepares the tables nevertheless, and needs some values.
    Frame.Begin = emitCFILabel();
    Frame.RAReg = 0;
  }
};
} // namespace

static MCStreamer *createStreamer(const Triple &, MCContext &Ctx,
                                  std::unique_ptr<MCAsmBackend> &&Backend,
                                  std::unique_ptr<MCObjectWriter> &&Writer,
                                  std::unique_ptr<MCCodeEmitter> &&Emitter) {
  auto *Streamer = new @ID@ELFStreamer(Ctx, std::move(Backend),
                                       std::move(Writer), std::move(Emitter));
  Streamer->getWriter().setELFHeaderEFlags(EFlags);
  return Streamer;
}

extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@TargetMC() {
  Target &T = get@ID@Target();
  RegisterMCAsmInfo<@ID@AsmInfo> AsmInfo(T);
  TargetRegistry::RegisterMCInstrInfo(T, createInstrInfo);
  TargetRegistry::RegisterMCRegInfo(T, createRegisterInfo);
  TargetRegistry::RegisterMCSubtargetInfo(T, createSubtargetInfo);
  TargetRegistry::RegisterMCInstPrinter(T, createInstPrinter);
  TargetRegistry::RegisterMCCodeEmitter(T, create@ID@CodeEmitter);
  TargetRegistry::RegisterMCAsmBackend(T, create@ID@AsmBackend);
  TargetRegistry::RegisterELFStreamer(T, createStreamer);
}
