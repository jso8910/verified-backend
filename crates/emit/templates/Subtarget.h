#ifndef LLVM_LIB_TARGET_@ID@_SUBTARGET_H
#define LLVM_LIB_TARGET_@ID@_SUBTARGET_H

#include "FrameLowering.h"
#include "InstrInfo.h"
#include "RegisterBankInfo.h"
#include "RegisterInfo.h"
#include "TargetLowering.h"
#include "llvm/CodeGen/GlobalISel/CallLowering.h"
#include "llvm/CodeGen/GlobalISel/InstructionSelector.h"
#include "llvm/CodeGen/GlobalISel/LegalizerInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include <memory>

#define GET_SUBTARGETINFO_HEADER
#include "@ID@GenSubtargetInfo.inc"

namespace llvm {

class @ID@TargetMachine;

class @ID@Subtarget : public @ID@GenSubtargetInfo {
  @ID@InstrInfo InstrInfo;
  @ID@FrameLowering FrameLowering;
  @ID@TargetLowering TLInfo;
  std::unique_ptr<CallLowering> CallLoweringInfo;
  std::unique_ptr<LegalizerInfo> Legalizer;
  std::unique_ptr<@ID@RegisterBankInfo> RegBankInfo;
  std::unique_ptr<InstructionSelector> InstSelector;

public:
  @ID@Subtarget(const Triple &TT, StringRef CPU, StringRef FS,
                const @ID@TargetMachine &TM);
  ~@ID@Subtarget() override;

  void ParseSubtargetFeatures(StringRef CPU, StringRef TuneCPU, StringRef FS);

  const @ID@InstrInfo *getInstrInfo() const override { return &InstrInfo; }
  const @ID@FrameLowering *getFrameLowering() const override {
    return &FrameLowering;
  }
  const @ID@RegisterInfo *getRegisterInfo() const override {
    return &InstrInfo.getRegisterInfo();
  }
  const @ID@TargetLowering *getTargetLowering() const override {
    return &TLInfo;
  }
  /// Only for the trial: LLVM schedules before it allocates registers.
  bool enableMachineScheduler() const override { return true; }
  const CallLowering *getCallLowering() const override {
    return CallLoweringInfo.get();
  }
  const LegalizerInfo *getLegalizerInfo() const override {
    return Legalizer.get();
  }
  const @ID@RegisterBankInfo *getRegBankInfo() const override {
    return RegBankInfo.get();
  }
  InstructionSelector *getInstructionSelector() const override {
    return InstSelector.get();
  }
};

} // namespace llvm

#endif
