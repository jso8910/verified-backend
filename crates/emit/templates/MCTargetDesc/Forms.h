// The assembly forms of the target, as data. The encoder, disassembler,
// assembly printer and assembly parser all read this table, so none of them
// has its own copy of an instruction's layout.
//
// Operands of an MCInst are registers, or numbers as assembly shows them: after
// scaling and rotation, and with a branch target as its distance from the
// instruction. `encode` and `decode` convert between such a value and the bits
// of the instruction's fields.

#ifndef LLVM_LIB_TARGET_@ID@_MCTARGETDESC_FORMS_H
#define LLVM_LIB_TARGET_@ID@_MCTARGETDESC_FORMS_H

#include "llvm/ADT/ArrayRef.h"
#include "llvm/ADT/StringRef.h"
#include "llvm/MC/MCRegister.h"
#include <cstdint>
#include <optional>
#include <string>
#include <utility>

namespace llvm {
class MCOperand;
}

namespace llvm::@ID@ {

/// Stands for `-0`, a SignMagnitude operand that subtracts zero.
constexpr int64_t NegativeZero = INT64_MIN;

struct FormRegister {
  uint32_t Value;
  MCPhysReg Register;
};

/// A name that assembly accepts for a register, without the prefix.
struct RegisterName {
  const char *Name;
  MCPhysReg Register;
};

struct FormName {
  uint32_t Value;
  const char *Text;
};

/// A relocation that fills exactly the fields of an operand.
struct FormRelocation {
  /// The ELF number.
  uint16_t Type;
  /// 0 for a plain symbol. Otherwise assembly must ask for the relocation with
  /// operators()[Specifier - 1]. An MCSpecifierExpr has the same number.
  uint8_t Specifier;
};

struct FormOperand {
  enum KindTy : uint8_t {
    Register,
    Immediate,
    /// A 32-bit number whose bits outside the fields are all ones.
    OnesElsewhere,
    /// Parameter is the distance that fields of zero stand for.
    PCRelative,
    /// The first field is 1 to add the rest and 0 to subtract it.
    SignMagnitude,
    /// The first field times Parameter is a right rotation of the rest within
    /// 32 bits. Always the smallest one that gives the value.
    Rotated,
    /// The encodings that Rotated leaves out. Its value is the fields' bits.
    /// Assembly shows the rest and then the rotation in bits, as `#4, #2`.
    ExplicitRotation,
    /// A mask. Bit N stands for the register with value N in Registers.
    RegisterList,
    /// Each value has its own text in Names. Others are invalid.
    Names,
  };

  const char *Name;
  KindTy Kind;
  bool Signed;
  /// Bits below the fields, which the instruction does not store. They are
  /// zeros, or ones for OnesElsewhere.
  uint8_t LowZeros;
  /// Width of the first field.
  uint8_t FirstWidth;
  int32_t Parameter;
  /// Positions in the MCInst, or -1. A register that is read and written has
  /// both, and they are the same register.
  int8_t Result;
  int8_t Input;
  /// The instruction's bit for each bit of the fields, both from the lowest.
  ArrayRef<uint8_t> Bits;
  /// The registers that a Register or RegisterList operand can name.
  ArrayRef<FormRegister> Registers;
  ArrayRef<FormName> Texts;
  /// For the distance to a word that the instruction loads: what to add to the
  /// value for the distance from the instruction. Otherwise nothing.
  std::optional<int32_t> WordBase;
  /// In the ABI's order. If several have the same specifier, use the first.
  ArrayRef<FormRelocation> Relocations;

  /// The position that has the operand's value.
  unsigned position() const { return Input >= 0 ? Input : Result; }

  /// The value of an MCInst's operand, or nothing for an expression.
  std::optional<int64_t> valueOf(const MCOperand &Operand) const;

  /// The fields' bits for a value, or nothing if they cannot hold it. For a
  /// register, the value is its number from Registers.
  std::optional<uint64_t> encode(int64_t Value) const;
  /// The value of the fields' bits, or nothing if they are invalid.
  std::optional<int64_t> decode(uint64_t Raw) const;

  /// Whether an instruction can refer to something this far from its start.
  bool reaches(int64_t Distance) const {
    return Kind != PCRelative || encode(Distance).has_value();
  }

  /// The bits for a distance from the instruction to the word that it loads.
  std::optional<uint64_t> encodeWord(int64_t Distance) const {
    return encode(Distance - *WordBase);
  }

  /// Puts the fields' bits at their places in an instruction.
  uint64_t insert(uint64_t Raw) const;
  /// Takes the fields' bits out of an instruction.
  uint64_t extract(uint64_t Instruction) const;

  /// The register with a number, or no register.
  MCRegister registerFor(uint64_t Number) const;

  /// The relocation for a symbol with this specifier, or null.
  const FormRelocation *relocationFor(unsigned Specifier) const;

  /// Whether an expression with this specifier can fill the operand.
  bool acceptsSymbol(unsigned Specifier) const {
    return relocationFor(Specifier) || (Specifier == 0 && WordBase);
  }

  /// The first field, and the rest.
  std::pair<uint64_t, uint64_t> split(uint64_t Raw) const;

private:
  std::optional<uint64_t> smallestRotation(uint32_t Value) const;
};

/// A piece of assembly text: Literal, or the operand with this index.
struct FormToken {
  const char *Literal;
  int8_t Operand;
};

/// Matches an instruction whose bits under Mask are Value.
struct FormPattern {
  uint64_t Mask;
  uint64_t Value;
};

struct Form {
  uint16_t Opcode;
  const char *Name;
  /// In bytes.
  uint8_t Size;
  /// The bits that no operand changes.
  uint64_t Bits;
  ArrayRef<FormOperand> Operands;
  ArrayRef<FormToken> Text;
  /// Every instruction of this form that the ISA allows matches one of these,
  /// and no instruction of another form does.
  ArrayRef<FormPattern> Encodings;
  /// Indexes of Register operands that must be different registers. Patterns
  /// cannot say that, so Encodings also match words where they are equal.
  ArrayRef<std::pair<uint8_t, uint8_t>> Distinct;

  /// An error message if two operands that must differ are one register.
  /// Operands with Unknown bits do not count.
  std::optional<std::string> equalRegisters(uint64_t Instruction,
                                            uint64_t Unknown = 0) const;
  /// Whether the ISA allows the instruction for some value of the Unknown bits.
  bool allows(uint64_t Instruction, uint64_t Unknown = 0) const;
};

/// The operand that is the distance to a word, or null. A form has at most one.
const FormOperand *wordOperand(const Form &F);

struct AliasOperand {
  enum KindTy : uint8_t {
    /// The operand is this number, or the register with this number.
    Value,
    /// The operand equals the one with this index, which may be itself.
    SameAs,
    /// SameAs, for a list of at least two registers.
    Several,
  };
  KindTy Kind;
  int64_t Number;
};

/// Another spelling of a form.
struct FormAlias {
  /// Index in forms().
  uint16_t Target;
  /// Whether to print it when it applies. The first such alias wins.
  bool Preferred;
  /// One for each operand of the target.
  ArrayRef<AliasOperand> Operands;
  /// Operand indexes refer to the target's operands.
  ArrayRef<FormToken> Text;
};

ArrayRef<Form> forms();
ArrayRef<FormAlias> aliases();
/// The first name of a register is the one to print.
ArrayRef<RegisterName> registerNames();
/// Names such as `%hi` in `%hi(symbol)`, which ask for a relocation.
ArrayRef<const char *> operators();
/// The form with this opcode, or null for LLVM's own and pseudo-instructions.
const Form *formOf(unsigned Opcode);

extern const char *const CommentMarker;
extern const char *const RegisterPrefix;
extern const char *const ImmediatePrefix;

} // namespace llvm::@ID@

#endif
