// Stub for unit 15 (rules and legalizer).

#include "LegalizerInfo.h"
#include "Subtarget.h"

using namespace llvm;

@ID@LegalizerInfo::@ID@LegalizerInfo(const @ID@Subtarget &ST) {
  verify(*ST.getInstrInfo());
}
