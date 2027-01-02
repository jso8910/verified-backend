// Compiled alone, with the Rules.inc of one trial, by `vb trial-rules`. It is no
// part of the compiler. Everything here is a constant, so loading it runs no code.
#include "../ABI.h"
#include "../MCTargetDesc/Forms.h"
#include "../RegisterInfo.h"
#include "RuleTable.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/Support/Compiler.h"

using namespace llvm;
using namespace llvm::@ID@;

namespace {
#include "Rules.inc"
} // namespace

// The names are the same for all ISAs, so that the compiler can say that a library
// is for another one.
extern "C" {
extern const char vbTrialFingerprint[];
extern const RuleTable vbTrialRules;
extern const char vbTrialNote[];

const char vbTrialFingerprint[] = VB_FINGERPRINT;
LLVM_REQUIRE_CONSTANT_INITIALIZATION
const RuleTable vbTrialRules = {OperationInfo,
                                Opcodes,
                                Rules,
                                RulesByOperation,
                                AdditionsChangeNothingElse,
                                Combines,
                                CombinesByOperation};
// Says which rules are unproved or hand-written, for a person who finds the file.
const char vbTrialNote[] =
#include "Note.inc"
    ;
}
