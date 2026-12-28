#ifndef LLVM_LIB_TARGET_@ID@_TARGETLOWERING_H
#define LLVM_LIB_TARGET_@ID@_TARGETLOWERING_H

#include "ABI.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "RegisterInfo.h"
#include "llvm/CodeGen/TargetLowering.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"

namespace llvm {

class @ID@TargetLowering : public TargetLowering {
public:
  @ID@TargetLowering(const TargetMachine &TM, const TargetSubtargetInfo &STI)
      : TargetLowering(TM, STI) {
    addRegisterClass(MVT::i32, &@ID@::GPRRegClass);
    computeRegisterProperties(STI.getRegisterInfo());

    setStackPointerRegisterToSaveRestore(@ID@::StackPointer);
    setMinFunctionAlignment(Align(@ID@::InstructionAlignment));
    setPrefFunctionAlignment(Align(@ID@::InstructionAlignment));
    setMaxAtomicSizeInBitsSupported(0);
    setMinStackArgumentAlignment(Align(4));
    setBooleanContents(ZeroOrOneBooleanContent);

    // Conservative defaults for IR-level passes; unit 15's LegalizerInfo
    // selects native instructions where the ISA provides them.
    setOperationAction({ISD::SDIV, ISD::UDIV, ISD::SREM, ISD::UREM, ISD::MUL},
                       MVT::i32, LibCall);
    setOperationAction({ISD::SDIVREM, ISD::UDIVREM, ISD::MULHS, ISD::MULHU,
                        ISD::SMUL_LOHI, ISD::UMUL_LOHI, ISD::ROTL, ISD::ROTR,
                        ISD::BSWAP, ISD::BITREVERSE, ISD::CTLZ, ISD::CTTZ,
                        ISD::CTPOP},
                       MVT::i32, Expand);
  }

  bool useSoftFloat() const override { return true; }
};

} // namespace llvm

#endif
