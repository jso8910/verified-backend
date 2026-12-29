// Reads assembly by trying the text of every form and alias in Forms.h.
//
// LLVM's own parser reads the expressions. It works on the live token stream,
// so a statement's tokens are kept and put back wherever an expression may
// start. Each place is read once, because that can define labels.

#include "MCTargetDesc/Forms.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "TargetInfo/TargetInfo.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/ADT/bit.h"
#include "llvm/MC/MCExpr.h"
#include "llvm/MC/MCInst.h"
#include "llvm/MC/MCParser/AsmLexer.h"
#include "llvm/MC/MCParser/MCTargetAsmParser.h"
#include "llvm/MC/MCStreamer.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/Casting.h"
#include "llvm/Support/Compiler.h"
#include <map>
#include <tuple>

using namespace llvm;
using namespace llvm::@ID@;

namespace {

/// A place in a statement. Text can end inside a token, as after `add` in
/// `addeq`.
struct Cursor {
  unsigned Token = 0;
  unsigned Offset = 0;
  /// The last character read belongs to a word that must not end here.
  bool InWord = false;
};

struct ParsedExpression {
  /// Null if there is none.
  const MCExpr *Value;
  unsigned End;
};

class @ID@AsmParser : public MCTargetAsmParser {
  StringMap<MCPhysReg> Registers;

  // The current statement.
  SmallVector<AsmToken, 16> Tokens;
  std::map<unsigned, ParsedExpression> Expressions;

  /// The best match so far. The lowest rank wins.
  using Rank = std::tuple<bool, int, int, unsigned>;
  std::optional<Rank> BestRank;
  MCInst Best;

  // The mistake furthest into the statement.
  unsigned ErrorToken;
  std::string ErrorMessage;

  std::nullopt_t fail(unsigned Token, StringRef Message);

  bool skip(StringRef Text, Cursor &At) const;
  std::optional<int64_t> matchRegister(const FormOperand &Operand, Cursor &At);
  std::optional<int64_t> matchRegisterList(const FormOperand &Operand,
                                           Cursor &At);
  std::optional<int64_t> matchRotation(const FormOperand &Operand, Cursor &At);
  ParsedExpression expressionAt(unsigned Token);
  const MCExpr *matchExpression(Cursor &At);
  MCOperand matchOperand(const FormOperand &Operand, Cursor &At);
  void match(const Form &F, const FormAlias *Alias, ArrayRef<FormToken> Text,
             Cursor At, SmallVectorImpl<MCOperand> &Values);
  void finish(const Form &F, const FormAlias *Alias,
              SmallVector<MCOperand, 8> Values);

public:
  @ID@AsmParser(const MCSubtargetInfo &STI, MCAsmParser &Parser,
                const MCInstrInfo &MII)
      : MCTargetAsmParser(STI, MII) {
    MCAsmParserExtension::Initialize(Parser);
    for (const RegisterName &Name : registerNames())
      Registers.try_emplace(Name.Name, Name.Register);
  }

  bool parseRegister(MCRegister &Reg, SMLoc &StartLoc,
                     SMLoc &EndLoc) override;
  ParseStatus tryParseRegister(MCRegister &Reg, SMLoc &StartLoc,
                               SMLoc &EndLoc) override;
  using MCTargetAsmParser::parseInstruction;
  bool parseInstruction(ParseInstructionInfo &Info, StringRef Name,
                        SMLoc Loc, OperandVector &Operands) override;
  bool matchAndEmitInstruction(SMLoc IDLoc, unsigned &Opcode,
                               OperandVector &Operands, MCStreamer &Out,
                               uint64_t &ErrorInfo,
                               bool MatchingInlineAsm) override;
  /// Only for Microsoft's inline assembly.
  void convertToMapAndConstraints(unsigned, const OperandVector &) override {}
};

} // namespace

/// The operand of an MCInst for a value, or an invalid one if the instruction
/// cannot hold it.
static MCOperand operandFor(const FormOperand &Operand, int64_t Value) {
  if (!Operand.encode(Value))
    return MCOperand();
  if (Operand.Kind == FormOperand::Register)
    return MCOperand::createReg(Operand.registerFor(Value));
  return MCOperand::createImm(Value);
}

static bool isWord(char C) { return isAlnum(C) || C == '_' || C == '.'; }

/// Records why a form does not fit. Reports the mistake that comes last,
/// because the forms that failed earlier are less likely to be the wanted one.
std::nullopt_t @ID@AsmParser::fail(unsigned Token, StringRef Message) {
  if (Token > ErrorToken) {
    ErrorToken = Token;
    ErrorMessage = Message.str();
  } else if (Token == ErrorToken && ErrorMessage != Message) {
    ErrorMessage = "invalid operand";
  }
  return std::nullopt;
}

/// Moves past the text of a form. A space in it matches any space or none, but
/// ends a word. Mnemonics can have upper-case letters.
bool @ID@AsmParser::skip(StringRef Text, Cursor &At) const {
  Cursor Next = At;
  for (char Wanted : Text) {
    if (isSpace(Wanted)) {
      if (Next.Offset != 0)
        return false;
      Next.InWord = false;
      continue;
    }
    if (Next.Token == Tokens.size())
      return false;
    if (Next.InWord && isWord(Wanted) && Next.Offset == 0)
      return false;
    StringRef Token = Tokens[Next.Token].getString();
    char Found = Token[Next.Offset];
    if (Next.Token == 0 ? toLower(Found) != toLower(Wanted) : Found != Wanted)
      return false;
    Next.InWord = isWord(Wanted);
    if (++Next.Offset == Token.size()) {
      ++Next.Token;
      Next.Offset = 0;
    }
  }
  At = Next;
  return true;
}

std::optional<int64_t> @ID@AsmParser::matchRegister(const FormOperand &Operand,
                                                    Cursor &At) {
  unsigned Start = At.Token;
  auto Found = Registers.end();
  if (skip(RegisterPrefix, At) && At.Token < Tokens.size())
    Found = Registers.find(Tokens[At.Token].getString());
  if (Found == Registers.end())
    return fail(Start, "expected a register");
  std::optional<int64_t> Number =
      Operand.valueOf(MCOperand::createReg(Found->second));
  if (!Number)
    fail(Start, "register not allowed here");
  At = {At.Token + 1};
  return Number;
}

/// Reads registers and ranges such as `r0, r4-r6`.
std::optional<int64_t>
@ID@AsmParser::matchRegisterList(const FormOperand &Operand, Cursor &At) {
  uint64_t Mask = 0;
  do {
    unsigned Start = At.Token;
    std::optional<int64_t> First = matchRegister(Operand, At);
    std::optional<int64_t> Last = First;
    if (First && skip("-", At))
      Last = matchRegister(Operand, At);
    if (!Last)
      return std::nullopt;
    if (*Last < *First)
      return fail(Start, "register range is in the wrong order");
    for (int64_t Number = *First; Number <= *Last; ++Number) {
      if (Mask >> Number & 1)
        return fail(Start, "register is in the list twice");
      if (Operand.registerFor(Number))
        Mask |= uint64_t(1) << Number;
    }
  } while (skip(",", At));
  return Mask;
}

/// Reads the two numbers of an ExplicitRotation.
std::optional<int64_t> @ID@AsmParser::matchRotation(const FormOperand &Operand,
                                                    Cursor &At) {
  unsigned Start = At.Token;
  int64_t Unrotated, Rotation;
  auto Number = [&](int64_t &Value) {
    if (!skip(ImmediatePrefix, At))
      return false;
    ParsedExpression Parsed = expressionAt(At.Token);
    At = {Parsed.End};
    return Parsed.Value && Parsed.Value->evaluateAsAbsolute(Value);
  };
  if (!Number(Unrotated) || !skip(",", At) || !Number(Rotation))
    return fail(Start, "expected a number and its rotation");
  uint64_t Raw = uint64_t(Rotation / Operand.Parameter)
                     << (Operand.Bits.size() - Operand.FirstWidth) |
                 Unrotated;
  auto [First, Rest] = Operand.split(Raw);
  if (int64_t(First * Operand.Parameter) == Rotation &&
      int64_t(Rest) == Unrotated)
    return Raw;
  return fail(At.Token - 1, "rotated number out of range");
}

ParsedExpression @ID@AsmParser::expressionAt(unsigned Token) {
  auto [Found, Inserted] = Expressions.try_emplace(Token);
  if (!Inserted)
    return Found->second;
  // The lexer is at the end of the statement.
  for (const AsmToken &T : reverse(drop_begin(Tokens, Token)))
    getLexer().UnLex(T);
  const MCExpr *Value = nullptr;
  if (getParser().parseExpression(Value)) {
    // This may not be an expression at all, so it is not yet a mistake.
    getParser().clearPendingErrors();
    Value = nullptr;
  }
  unsigned End = Tokens.size();
  for (; getLexer().isNot(AsmToken::EndOfStatement); Lex())
    --End;
  return Found->second = {Value, End};
}

/// Reads an expression, or one in a relocation operator such as `%hi(symbol)`.
const MCExpr *@ID@AsmParser::matchExpression(Cursor &At) {
  unsigned Start = At.Token;
  for (auto [Index, Operator] : enumerate(operators())) {
    Cursor Inner = At;
    if (!skip(Operator, Inner) || !skip("(", Inner))
      continue;
    ParsedExpression Parsed = expressionAt(Inner.Token);
    Inner = {Parsed.End};
    if (Parsed.Value && skip(")", Inner)) {
      At = Inner;
      return MCSpecifierExpr::create(Parsed.Value, Index + 1, getContext(),
                                     Tokens[Start].getLoc());
    }
  }
  if (Start == Tokens.size())
    return nullptr;
  ParsedExpression Parsed = expressionAt(Start);
  if (Parsed.Value)
    At = {Parsed.End};
  return Parsed.Value;
}

/// Reads any operand but Names. The result is invalid if it does not fit.
MCOperand @ID@AsmParser::matchOperand(const FormOperand &Operand, Cursor &At) {
  std::optional<int64_t> Value;
  switch (Operand.Kind) {
  case FormOperand::Register:
    Value = matchRegister(Operand, At);
    break;
  case FormOperand::RegisterList:
    Value = matchRegisterList(Operand, At);
    break;
  case FormOperand::ExplicitRotation:
    Value = matchRotation(Operand, At);
    break;
  default: {
    unsigned Start = At.Token;
    bool HasPrefix = skip(ImmediatePrefix, At);
    unsigned First = At.Token;
    const MCExpr *Expression = matchExpression(At);
    if (!Expression) {
      fail(First, "expected an expression");
      return MCOperand();
    }
    int64_t Number;
    if (!Expression->evaluateAsAbsolute(Number)) {
      const auto *Specified = dyn_cast<MCSpecifierExpr>(Expression);
      if (Operand.acceptsSymbol(Specified ? Specified->getSpecifier() : 0))
        return MCOperand::createExpr(Expression);
      fail(First, "symbol or operator not allowed here");
      return MCOperand();
    }
    // LLVM replaces a symbol by the number that it was set to. The operand would
    // then not mean what it means if the symbol is set later.
    auto IsName = [](const AsmToken &T) { return T.is(AsmToken::Identifier); };
    auto Read = ArrayRef(Tokens).slice(First, At.Token - First);
    if (Operand.acceptsSymbol(0) && any_of(Read, IsName)) {
      fail(First, "a symbol that is an address must be set after its use");
      return MCOperand();
    }
    if (!HasPrefix) {
      fail(Start, "a number needs a prefix");
      return MCOperand();
    }
    // The expression has lost the sign of `-0`.
    bool IsNegativeZero = Number == 0 && At.Token == First + 2 &&
                          Tokens[First].is(AsmToken::Minus);
    if (IsNegativeZero && Operand.Kind == FormOperand::SignMagnitude)
      Number = NegativeZero;
    MCOperand Result = operandFor(Operand, Number);
    if (!Result.isValid())
      fail(First, "number out of range or misaligned");
    return Result;
  }
  }
  return Value ? operandFor(Operand, *Value) : MCOperand();
}

/// Matches the rest of a form's text, and keeps every way to read it that is
/// better than the best one so far.
void @ID@AsmParser::match(const Form &F, const FormAlias *Alias,
                          ArrayRef<FormToken> Text, Cursor At,
                          SmallVectorImpl<MCOperand> &Values) {
  if (Text.empty()) {
    if (At.Token == Tokens.size())
      finish(F, Alias, {Values.begin(), Values.end()});
    else
      fail(At.Token, "unexpected token");
    return;
  }
  FormToken Next = Text.front();
  Text = Text.drop_front();
  if (Next.Literal) {
    if (skip(Next.Literal, At))
      match(F, Alias, Text, At, Values);
    else
      fail(At.Token, At.Token == Tokens.size() ? "too few operands"
                                               : "unexpected token");
    return;
  }
  const FormOperand &Operand = F.Operands[Next.Operand];
  MCOperand &Value = Values[Next.Operand];
  if (Operand.Kind == FormOperand::Names) {
    // One name can be the start of another, so try all of them.
    for (const FormName &Name : Operand.Texts) {
      Cursor After = At;
      if (!skip(Name.Text, After))
        continue;
      Value = MCOperand::createImm(Name.Value);
      match(F, Alias, Text, After, Values);
    }
    fail(At.Token, "unexpected token");
    return;
  }
  if (At.Offset != 0)
    return;
  Value = matchOperand(Operand, At);
  if (Value.isValid())
    match(F, Alias, Text, At, Values);
}

void @ID@AsmParser::finish(const Form &F, const FormAlias *Alias,
                           SmallVector<MCOperand, 8> Values) {
  if (Alias)
    for (auto [Index, Wanted] : enumerate(Alias->Operands)) {
      std::optional<int64_t> Number = Wanted.Number;
      if (Wanted.Kind != AliasOperand::Value)
        Number = F.Operands[*Number].valueOf(Values[*Number]);
      if (Wanted.Kind == AliasOperand::Several && Number &&
          popcount(uint64_t(*Number)) < 2)
        return void(fail(Tokens.size(), "the list needs at least two registers"));
      // An operand that equals itself can be an expression.
      if (Wanted.Kind != AliasOperand::Value && Wanted.Number == int64_t(Index))
        continue;
      if (Number)
        Values[Index] = operandFor(F.Operands[Index], *Number);
      if (!Number || !Values[Index].isValid())
        return void(fail(Tokens.size(), "invalid operand"));
    }

  SmallVector<MCOperand, 8> Operands;
  uint64_t Bits = F.Bits;
  bool HasSymbol = false;
  int Reach = 0;
  for (auto [Operand, Value] : zip_equal(F.Operands, Values)) {
    for (int Position : {int(Operand.Result), int(Operand.Input)}) {
      if (Position >= int(Operands.size()))
        Operands.resize(Position + 1);
      if (Position >= 0)
        Operands[Position] = Value;
    }
    if (Value.isExpr()) {
      HasSymbol = true;
      Reach = std::max<int>(Reach, Operand.Bits.size() + Operand.LowZeros);
    } else {
      Bits |= Operand.insert(*Operand.encode(*Operand.valueOf(Value)));
    }
  }
  // This counts as a later mistake than all others, because every operand fits.
  // So the message for `push {sp}` is not about a list of several registers.
  if (auto Problem = F.equalRegisters(Bits))
    return void(fail(Tokens.size() + 1, *Problem));
  // Whether a symbol gives an allowed instruction is known only when linking.
  if (!HasSymbol && !F.allows(Bits))
    return void(fail(Tokens.size(), "the ISA does not allow these operands together"));

  // Prefer numbers to symbols, since a register's name can also be a symbol.
  // Numbers fit or not, so use the shortest instruction. The distance to a
  // symbol is unknown, so use the instruction that reaches furthest.
  Rank New{HasSymbol, HasSymbol ? -Reach : 0, F.Size, F.Opcode};
  if (!BestRank || New < *BestRank) {
    BestRank = New;
    Best.setOpcode(F.Opcode);
    Best.setOperands(Operands);
  }
}

bool @ID@AsmParser::parseInstruction(ParseInstructionInfo &, StringRef Name,
                                     SMLoc Loc, OperandVector &) {
  Tokens.assign(1, AsmToken(AsmToken::Identifier,
                            StringRef(Loc.getPointer(), Name.size())));
  Expressions.clear();
  BestRank.reset();
  ErrorToken = 0;
  ErrorMessage = "unknown instruction";
  for (; getLexer().isNot(AsmToken::EndOfStatement); Lex()) {
    if (getLexer().is(AsmToken::Error))
      return true;
    Tokens.push_back(getTok());
  }
  SMLoc End = getTok().getLoc();

  auto Try = [&](const Form &F, const FormAlias *Alias,
                 ArrayRef<FormToken> Text) {
    SmallVector<MCOperand, 8> Values(F.Operands.size());
    match(F, Alias, Text, Cursor(), Values);
  };
  for (const Form &F : forms())
    Try(F, nullptr, F.Text);
  for (const FormAlias &Alias : aliases())
    Try(forms()[Alias.Target], &Alias, Alias.Text);

  Lex();
  if (BestRank)
    return false;
  if (ErrorToken == 0)
    ErrorMessage = "unknown instruction";
  return Error(ErrorToken < Tokens.size() ? Tokens[ErrorToken].getLoc() : End,
               ErrorMessage);
}

bool @ID@AsmParser::matchAndEmitInstruction(SMLoc IDLoc, unsigned &Opcode,
                                            OperandVector &, MCStreamer &Out,
                                            uint64_t &, bool) {
  Best.setLoc(IDLoc);
  Opcode = Best.getOpcode();
  Out.emitInstruction(Best, getSTI());
  return false;
}

/// For directives. Instructions use matchRegister.
ParseStatus @ID@AsmParser::tryParseRegister(MCRegister &Reg, SMLoc &StartLoc,
                                            SMLoc &EndLoc) {
  StartLoc = getTok().getLoc();
  AsmToken Prefix = getTok();
  bool HasPrefix = *RegisterPrefix && Prefix.getString() == RegisterPrefix;
  if (HasPrefix)
    Lex();
  auto Found = Registers.find(getTok().getString());
  if (Found == Registers.end()) {
    if (HasPrefix)
      getLexer().UnLex(Prefix);
    return ParseStatus::NoMatch;
  }
  Reg = Found->second;
  EndLoc = getTok().getEndLoc();
  Lex();
  return ParseStatus::Success;
}

bool @ID@AsmParser::parseRegister(MCRegister &Reg, SMLoc &StartLoc,
                                  SMLoc &EndLoc) {
  if (tryParseRegister(Reg, StartLoc, EndLoc).isSuccess())
    return false;
  return Error(StartLoc, "expected a register");
}

extern "C" LLVM_ABI LLVM_EXTERNAL_VISIBILITY void
LLVMInitialize@ID@AsmParser() {
  RegisterMCAsmParser<@ID@AsmParser> X(get@ID@Target());
}
