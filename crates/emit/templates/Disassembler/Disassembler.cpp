#include "../MCTargetDesc/Bytes.h"
#include "../MCTargetDesc/Forms.h"
#include "../MCTargetDesc/MCTargetDesc.h"
#include "../TargetInfo/TargetInfo.h"
#include "llvm/MC/MCDisassembler/MCDisassembler.h"
#include "llvm/MC/MCInst.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/Compiler.h"

using namespace llvm;
using namespace llvm::@ID@;

/// The form that allows the instruction at the start of Bytes, or null. No
/// other form allows it, whatever its size.
static const Form *findForm(ArrayRef<uint8_t> Bytes, uint64_t &Instruction) {
  // The size that Instruction was read with.
  unsigned Size = 0;
  for (const Form &F : forms()) {
    if (F.Size > Bytes.size())
      continue;
    if (F.Size != Size) {
      Size = F.Size;
      Instruction = readBytes(Bytes.data(), Size, InstructionOrder);
    }
    if (F.allows(Instruction))
      return &F;
  }
  return nullptr;
}

namespace {
class @ID@Disassembler : public MCDisassembler {
public:
  using MCDisassembler::MCDisassembler;

  DecodeStatus getInstruction(MCInst &MI, uint64_t &Size,
                              ArrayRef<uint8_t> Bytes, uint64_t,
                              raw_ostream &) const override {
    // How much to skip after a failure.
    Size = std::min<uint64_t>(InstructionAlignment, Bytes.size());
    uint64_t Instruction;
    const Form *F = findForm(Bytes, Instruction);
    if (!F)
      return Fail;
    SmallVector<MCOperand, 8> Operands;
    auto Set = [&](int Position, MCOperand Value) {
      if (Position < 0)
        return;
      if (Operands.size() <= unsigned(Position))
        Operands.resize(Position + 1);
      Operands[Position] = Value;
    };
    for (const FormOperand &Operand : F->Operands) {
      std::optional<int64_t> Value =
          Operand.decode(Operand.extract(Instruction));
      if (!Value)
        return Fail;
      MCOperand Decoded =
          Operand.Kind == FormOperand::Register
              ? MCOperand::createReg(Operand.registerFor(*Value))
              : MCOperand::createImm(*Value);
      Set(Operand.Result, Decoded);
      Set(Operand.Input, Decoded);
    }
    MI.setOpcode(F->Opcode);
    for (const MCOperand &Operand : Operands)
      MI.addOperand(Operand);
    Size = F->Size;
    return Success;
  }
};
} // namespace

static MCDisassembler *createDisassembler(const Target &,
                                          const MCSubtargetInfo &Subtarget,
                                          MCContext &Ctx) {
  return new @ID@Disassembler(Subtarget, Ctx);
}

extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@Disassembler() {
  TargetRegistry::RegisterMCDisassembler(get@ID@Target(), createDisassembler);
}
