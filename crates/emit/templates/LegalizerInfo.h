#ifndef LLVM_LIB_TARGET_@ID@_LEGALIZERINFO_H
#define LLVM_LIB_TARGET_@ID@_LEGALIZERINFO_H

#include "llvm/CodeGen/GlobalISel/LegalizerInfo.h"

namespace llvm {

class GAnyLoad;
class GStore;
class MachineIRBuilder;
class @ID@Subtarget;

/// Turns all values into 32-bit integers and pointers, and operations without a
/// rule into others.
class @ID@LegalizerInfo : public LegalizerInfo {
public:
  explicit @ID@LegalizerInfo(const @ID@Subtarget &ST);

  bool legalizeCustom(LegalizerHelper &Helper, MachineInstr &MI,
                      LostDebugLocObserver &LocObserver) const override;
  bool legalizeIntrinsic(LegalizerHelper &Helper,
                         MachineInstr &MI) const override;

private:
  // LLVM's own splitting does not support big-endian targets.
  void splitLoad(GAnyLoad &MI, MachineIRBuilder &Builder) const;
  void splitStore(GStore &MI, MachineIRBuilder &Builder) const;
  void legalizeJumpTable(MachineInstr &MI, MachineIRBuilder &Builder) const;
  void legalizeVAStart(MachineInstr &MI, MachineIRBuilder &Builder) const;
};

} // namespace llvm

#endif
