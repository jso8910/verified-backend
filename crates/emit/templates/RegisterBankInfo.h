#ifndef LLVM_LIB_TARGET_@ID@_REGISTERBANKINFO_H
#define LLVM_LIB_TARGET_@ID@_REGISTERBANKINFO_H

#include "llvm/CodeGen/RegisterBankInfo.h"

#define GET_REGBANK_DECLARATIONS
#include "@ID@GenRegisterBank.inc"

namespace llvm {

class TargetRegisterInfo;

class @ID@GenRegisterBankInfo : public RegisterBankInfo {
protected:
#define GET_TARGET_REGBANK_CLASS
#include "@ID@GenRegisterBank.inc"
};

class @ID@RegisterBankInfo final : public @ID@GenRegisterBankInfo {
public:
  explicit @ID@RegisterBankInfo(const TargetRegisterInfo &TRI);

  const RegisterBank &getRegBankFromRegClass(const TargetRegisterClass &RC,
                                             LLT Ty) const override;

  const InstructionMapping &
  getInstrMapping(const MachineInstr &MI) const override;
};

} // namespace llvm

#endif
