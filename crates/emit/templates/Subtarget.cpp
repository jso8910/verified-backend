#include "Subtarget.h"
#include "CallLowering.h"
#include "InstructionSelector.h"
#include "LegalizerInfo.h"
#include "TargetMachine.h"

#define DEBUG_TYPE "@ID@-subtarget"
#define GET_SUBTARGETINFO_TARGET_DESC
#define GET_SUBTARGETINFO_CTOR
#include "@ID@GenSubtargetInfo.inc"

#include "llvm/Support/CommandLine.h"
using namespace llvm;

// Only for the trial of the scheduler.
static cl::opt<bool> TrialUnit("@NAME@-trial-unit-latency", cl::Hidden);
static StringRef cpu(StringRef CPU) {
  return TrialUnit ? "trial-unit" : CPU.empty() ? StringRef("generic") : CPU;
}

@ID@Subtarget::@ID@Subtarget(const Triple &TT, StringRef CPU, StringRef FS,
                             const @ID@TargetMachine &TM)
    : @ID@GenSubtargetInfo(TT, cpu(CPU),
                           cpu(CPU), FS),
      InstrInfo(*this), FrameLowering(*this), TLInfo(TM, *this),
      CallLoweringInfo(std::make_unique<@ID@CallLowering>(TLInfo)),
      Legalizer(std::make_unique<@ID@LegalizerInfo>(*this)),
      RegBankInfo(
          std::make_unique<@ID@RegisterBankInfo>(InstrInfo.getRegisterInfo())),
      InstSelector(create@ID@InstructionSelector(*RegBankInfo)) {
  StringRef EffectiveCPU = cpu(CPU);
  ParseSubtargetFeatures(EffectiveCPU, EffectiveCPU, FS);
}

@ID@Subtarget::~@ID@Subtarget() = default;
