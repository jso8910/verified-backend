#ifndef LLVM_LIB_TARGET_@ID@_TARGETLOWERING_H
#define LLVM_LIB_TARGET_@ID@_TARGETLOWERING_H

#include "ABI.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "Processor.h"
#include "RegisterInfo.h"
#include "Rules.h"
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

    // Only passes before instruction selection read these. @ID@LegalizerInfo
    // decides what becomes of the operations.
    setOperationAction({ISD::SDIV, ISD::UDIV, ISD::SREM, ISD::UREM, ISD::MUL},
                       MVT::i32, LibCall);
    setOperationAction({ISD::SDIVREM, ISD::UDIVREM, ISD::MULHS, ISD::MULHU,
                        ISD::SMUL_LOHI, ISD::UMUL_LOHI, ISD::ROTL, ISD::ROTR,
                        ISD::BSWAP, ISD::BITREVERSE, ISD::CTLZ, ISD::CTTZ,
                        ISD::CTPOP},
                       MVT::i32, Expand);
  }

  bool isLegalAddressingMode(const DataLayout &DL, const AddrMode &AM, Type *Ty,
                             unsigned AS,
                             Instruction *I = nullptr) const override;

  bool isLegalAddImmediate(int64_t Value) const override {
    return @ID@::processor::contains(@ID@::processor::AddedNumbers, Value);
  }

  bool isLegalICmpImmediate(int64_t Value) const override {
    return @ID@::processor::contains(@ID@::processor::ComparedNumbers, Value);
  }

  bool useSoftFloat() const override { return true; }

  /// Whether a division by a constant should stay one. Otherwise the combiner
  /// multiplies instead, which needs the upper half of a product.
  bool isIntDivCheap(EVT VT, AttributeList) const override {
    using @ID@::RuleOp, @ID@::RuleSelector;
    return VT.getSizeInBits() > 32 || !RuleSelector::covers(RuleOp::Mul) ||
           !RuleSelector::covers(RuleOp::Mulhu);
  }

  /// Whether LLVM's Localizer moves a constant to its uses, and repeats it there. Not if
  /// its value is loaded: a register that keeps it is cheaper, for example in a loop.
  /// Floating-point constants always move. Where they are loaded, measurements showed
  /// faster and smaller code.
  bool shouldLocalize(const MachineInstr &MI,
                      const TargetTransformInfo *TTI) const override;

  /// Replaces P_SELECT, which needs new blocks, so the selector cannot do it.
  MachineBasicBlock *
  EmitInstrWithCustomInserter(MachineInstr &MI,
                              MachineBasicBlock *MBB) const override;
};

} // namespace llvm

#endif
