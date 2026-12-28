// Stub for unit 15 (rules and instruction selection).

#include "InstructionSelector.h"
#include "InstrInfo.h"
#include "RegisterBankInfo.h"
#include "Subtarget.h"
#include "TargetMachine.h"
#include "llvm/ADT/Twine.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/Support/ErrorHandling.h"

using namespace llvm;

namespace {

class @ID@InstructionSelector : public InstructionSelector {
  const @ID@InstrInfo &TII;

public:
  @ID@InstructionSelector(const @ID@TargetMachine &TM, const @ID@Subtarget &STI,
                          const @ID@RegisterBankInfo &RBI)
      : InstructionSelector(), TII(*STI.getInstrInfo()) {}

  /// For selectors that TableGen writes.
  void setupGeneratedPerFunctionState(MachineFunction &) override {}

  bool select(MachineInstr &I) override {
    if (!isPreISelGenericOpcode(I.getOpcode()))
      return true;
    reportFatalUsageError(
        "instruction selection is not implemented yet (unit 15): " +
        Twine(TII.getName(I.getOpcode())));
  }
};

} // namespace

InstructionSelector *
llvm::create@ID@InstructionSelector(const @ID@TargetMachine &TM,
                                    const @ID@Subtarget &STI,
                                    const @ID@RegisterBankInfo &RBI) {
  return new @ID@InstructionSelector(TM, STI, RBI);
}
