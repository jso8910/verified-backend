#ifndef LLVM_LIB_TARGET_@ID@_LEGALIZERINFO_H
#define LLVM_LIB_TARGET_@ID@_LEGALIZERINFO_H

#include "llvm/CodeGen/GlobalISel/LegalizerInfo.h"

namespace llvm {

class @ID@Subtarget;

// Owned by unit 15.
struct @ID@LegalizerInfo : public LegalizerInfo {
  explicit @ID@LegalizerInfo(const @ID@Subtarget &ST);
};

} // namespace llvm

#endif
