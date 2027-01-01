#ifndef LLVM_LIB_TARGET_@ID@_TARGETTRANSFORMINFO_H
#define LLVM_LIB_TARGET_@ID@_TARGETTRANSFORMINFO_H

#include "Processor.h"
#include "Subtarget.h"
#include "TargetMachine.h"
#include "llvm/CodeGen/BasicTTIImpl.h"

namespace llvm {

/// Tells LLVM's passes over LLVM IR about the processor. The base class asks
/// @ID@TargetLowering about addresses and constants.
class @ID@TTIImpl final : public BasicTTIImplBase<@ID@TTIImpl> {
  using BaseT = BasicTTIImplBase<@ID@TTIImpl>;
  friend BaseT;

  const @ID@Subtarget *ST;
  const TargetLoweringBase *TLI;

  const @ID@Subtarget *getST() const { return ST; }
  const TargetLoweringBase *getTLI() const { return TLI; }

public:
  @ID@TTIImpl(const @ID@TargetMachine *TM, const Function &F)
      : BaseT(TM, F.getDataLayout()), ST(TM->getSubtargetImpl(F)),
        TLI(ST->getTargetLowering()) {}

  unsigned getNumberOfRegisters(unsigned ClassID) const override {
    // There are no vector registers. But with the answer 0, LLVM's VectorCombine would no
    // longer take apart the vectors of some C programs, which are then refused.
    if (ClassID == getRegisterClassForType(/*Vector=*/true))
      return BaseT::getNumberOfRegisters(ClassID);
    return @ID@::processor::AllocatableRegisters;
  }

  /// TypePromotion calculates with numbers up to this size.
  TypeSize getRegisterBitWidth(TargetTransformInfo::RegisterKind Kind) const override {
    if (Kind != TargetTransformInfo::RGK_Scalar)
      return BaseT::getRegisterBitWidth(Kind);
    return TypeSize::getFixed(@ID@::processor::RegisterBits);
  }

  /// For a trial: with 2, Localizer repeats the address of a symbol for at most two uses.
  unsigned getGISelRematGlobalCost() const override {
    return @ID@::calculatesAgain('g') ? 2 : BaseT::getGISelRematGlobalCost();
  }

  /// Chooses the loop with the fewest instructions, and only then the one with the
  /// fewest registers. RISC-V's backend has the same order.
  bool isLSRCostLess(const TargetTransformInfo::LSRCost &A,
                     const TargetTransformInfo::LSRCost &B) const override {
    if (A.Insns != B.Insns)
      return A.Insns < B.Insns;
    return BaseT::isLSRCostLess(A, B);
  }
};

} // namespace llvm

#endif
