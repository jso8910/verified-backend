#include "Forms.h"
#include "MCTargetDesc.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/bit.h"
#include "llvm/MC/MCInst.h"
#include "llvm/Support/MathExtras.h"
#include <vector>

using namespace llvm;
using namespace llvm::@ID@;

namespace {
#include "Forms.inc"
} // namespace

const char *const llvm::@ID@::CommentMarker = @COMMENT@;
const char *const llvm::@ID@::RegisterPrefix = @REGISTER_PREFIX@;
const char *const llvm::@ID@::ImmediatePrefix = @IMMEDIATE_PREFIX@;

ArrayRef<Form> llvm::@ID@::forms() { return FormTable; }
ArrayRef<FormAlias> llvm::@ID@::aliases() { return AliasTable; }
ArrayRef<RegisterName> llvm::@ID@::registerNames() { return NameTable; }
ArrayRef<const char *> llvm::@ID@::operators() { return OperatorTable; }

const Form *llvm::@ID@::formOf(unsigned Opcode) {
  static const std::vector<const Form *> ByOpcode = [] {
    std::vector<const Form *> Result(INSTRUCTION_LIST_END);
    for (const Form &F : FormTable)
      Result[F.Opcode] = &F;
    return Result;
  }();
  return Opcode < ByOpcode.size() ? ByOpcode[Opcode] : nullptr;
}

const FormOperand *llvm::@ID@::wordOperand(const Form &F) {
  auto *Found = find_if(F.Operands, [](const FormOperand &Operand) {
    return Operand.WordBase.has_value();
  });
  return Found == F.Operands.end() ? nullptr : Found;
}

std::optional<std::string> Form::equalRegisters(uint64_t Instruction,
                                                uint64_t Unknown) const {
  auto IsKnown = [&](const FormOperand &Operand) {
    return (Operand.insert(~uint64_t(0)) & Unknown) == 0;
  };
  for (auto [First, Second] : Distinct) {
    const FormOperand &A = Operands[First], &B = Operands[Second];
    if (IsKnown(A) && IsKnown(B) &&
        A.extract(Instruction) == B.extract(Instruction))
      return std::string(A.Name) + " and " + B.Name +
             " must be different registers";
  }
  return std::nullopt;
}

bool Form::allows(uint64_t Instruction, uint64_t Unknown) const {
  return any_of(Encodings,
                [&](const FormPattern &Pattern) {
                  return ((Instruction ^ Pattern.Value) & Pattern.Mask &
                          ~Unknown) == 0;
                }) &&
         !equalRegisters(Instruction, Unknown);
}

uint64_t FormOperand::insert(uint64_t Raw) const {
  uint64_t Instruction = 0;
  for (auto [I, Bit] : enumerate(Bits))
    Instruction |= (Raw >> I & 1) << Bit;
  return Instruction;
}

uint64_t FormOperand::extract(uint64_t Instruction) const {
  uint64_t Raw = 0;
  for (auto [I, Bit] : enumerate(Bits))
    Raw |= (Instruction >> Bit & 1) << I;
  return Raw;
}

std::optional<int64_t> FormOperand::valueOf(const MCOperand &Operand) const {
  if (Operand.isImm())
    return Operand.getImm();
  if (!Operand.isReg())
    return std::nullopt;
  const auto *Found = find_if(Registers, [&](FormRegister R) {
    return MCRegister(R.Register) == Operand.getReg();
  });
  if (Found == Registers.end())
    return std::nullopt;
  return Found->Value;
}

MCRegister FormOperand::registerFor(uint64_t Number) const {
  const auto *Found =
      find_if(Registers, [&](FormRegister R) { return R.Value == Number; });
  return Found == Registers.end() ? MCRegister() : MCRegister(Found->Register);
}

const FormRelocation *FormOperand::relocationFor(unsigned Specifier) const {
  const auto *Found = find_if(Relocations, [&](const FormRelocation &R) {
    return R.Specifier == Specifier;
  });
  return Found == Relocations.end() ? nullptr : Found;
}

std::pair<uint64_t, uint64_t> FormOperand::split(uint64_t Raw) const {
  unsigned RestWidth = Bits.size() - FirstWidth;
  return {Raw >> RestWidth, Raw & maskTrailingOnes<uint64_t>(RestWidth)};
}

std::optional<uint64_t> FormOperand::smallestRotation(uint32_t Value) const {
  unsigned RestWidth = Bits.size() - FirstWidth;
  for (uint64_t N = 0; N < uint64_t(1) << FirstWidth; ++N) {
    uint32_t Unrotated = llvm::rotl(Value, int(N * Parameter));
    if (isUIntN(RestWidth, Unrotated))
      return N << RestWidth | Unrotated;
  }
  return std::nullopt;
}

std::optional<int64_t> FormOperand::decode(uint64_t Raw) const {
  int64_t Number = Signed ? SignExtend64(Raw, Bits.size()) : int64_t(Raw);
  switch (Kind) {
  case Immediate:
    return Number * (int64_t(1) << LowZeros);
  case OnesElsewhere:
    return maskTrailingOnes<uint32_t>(32) &
           ~((Raw ^ maskTrailingOnes<uint64_t>(Bits.size())) << LowZeros);
  case PCRelative:
    return Number * (int64_t(1) << LowZeros) + Parameter;
  case SignMagnitude: {
    auto [Add, Magnitude] = split(Raw);
    int64_t Scaled = Magnitude << LowZeros;
    if (Add)
      return Scaled;
    return Scaled == 0 ? NegativeZero : -Scaled;
  }
  case Rotated:
  case ExplicitRotation: {
    auto [Rotation, Unrotated] = split(Raw);
    uint32_t Value = llvm::rotr(uint32_t(Unrotated), int(Rotation * Parameter));
    bool IsSmallest = smallestRotation(Value) == Raw;
    if (IsSmallest != (Kind == Rotated))
      return std::nullopt;
    if (Kind == ExplicitRotation)
      return Raw;
    return Signed ? int64_t(int32_t(Value)) : int64_t(Value);
  }
  case Register:
    if (!registerFor(Raw))
      return std::nullopt;
    return Raw;
  case RegisterList:
    return Raw;
  case Names:
    if (none_of(Texts, [&](const FormName &N) { return N.Value == Raw; }))
      return std::nullopt;
    return Raw;
  }
  llvm_unreachable("covered switch");
}

std::optional<uint64_t> FormOperand::encode(int64_t Value) const {
  uint64_t Raw;
  // The only bits that could stand for the value. `decode` then finds values
  // that are out of range or misaligned.
  if (Kind == SignMagnitude) {
    bool Subtracts = Value < 0;
    uint64_t Magnitude =
        Value == NegativeZero ? 0 : (Subtracts ? 0 - uint64_t(Value) : Value);
    Raw = split(Magnitude >> LowZeros).second |
          uint64_t(!Subtracts) << (Bits.size() - FirstWidth);
  } else if (Kind == Rotated) {
    Raw = smallestRotation(uint32_t(Value)).value_or(0);
  } else {
    int64_t Base = Kind == PCRelative ? Parameter : 0;
    // Unsigned, because the difference may not fit.
    int64_t Distance = int64_t(uint64_t(Value) - uint64_t(Base));
    Raw = (Distance >> LowZeros) & maskTrailingOnes<uint64_t>(Bits.size());
  }
  if (decode(Raw) != Value)
    return std::nullopt;
  return Raw;
}
