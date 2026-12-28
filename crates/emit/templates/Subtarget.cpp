#include "Subtarget.h"
#include "CallLowering.h"
#include "InstructionSelector.h"
#include "LegalizerInfo.h"
#include "TargetMachine.h"

#define DEBUG_TYPE "@ID@-subtarget"
#define GET_SUBTARGETINFO_TARGET_DESC
#define GET_SUBTARGETINFO_CTOR
#include "@ID@GenSubtargetInfo.inc"

using namespace llvm;

@ID@Subtarget::@ID@Subtarget(const Triple &TT, StringRef CPU, StringRef FS,
                             const @ID@TargetMachine &TM)
    : @ID@GenSubtargetInfo(TT, CPU.empty() ? StringRef("generic") : CPU,
                           CPU.empty() ? StringRef("generic") : CPU, FS),
      InstrInfo(*this), FrameLowering(*this), TLInfo(TM, *this),
      CallLoweringInfo(std::make_unique<@ID@CallLowering>(TLInfo)),
      Legalizer(std::make_unique<@ID@LegalizerInfo>(*this)),
      RegBankInfo(
          std::make_unique<@ID@RegisterBankInfo>(InstrInfo.getRegisterInfo())),
      InstSelector(create@ID@InstructionSelector(TM, *this, *RegBankInfo)) {
  StringRef EffectiveCPU = CPU.empty() ? StringRef("generic") : CPU;
  ParseSubtargetFeatures(EffectiveCPU, EffectiveCPU, FS);
}

@ID@Subtarget::~@ID@Subtarget() = default;
