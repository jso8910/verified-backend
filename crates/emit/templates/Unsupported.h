#ifndef LLVM_LIB_TARGET_@ID@_UNSUPPORTED_H
#define LLVM_LIB_TARGET_@ID@_UNSUPPORTED_H

#include "llvm/ADT/STLFunctionalExtras.h"
#include "llvm/ADT/Twine.h"
#include "llvm/IR/DiagnosticInfo.h"

namespace llvm {

class FunctionPass;
class MachineFunction;
class Module;

namespace @ID@ {

/// Reports that F uses something that this compiler does not support. The
/// caller must go on, with any code: LLVM writes no output after an error, and
/// its fatal errors would look like a crash of Clang.
void reportUnsupported(const Function &F, const Twine &Message,
                       const DiagnosticLocation &Where = {});

/// Reports what the function uses that the later passes would ignore, or only
/// describe badly. Returns false if there is something. Only errors that are found
/// here can name a line of the source.
bool checkFeatures(const Function &F);

/// Reports the uses of functions that unwind the stack. This must run before
/// LLVM's passes, which can add such calls for `cleanup`.
void checkUnwinding(const Module &M);

/// Runs one of LLVM's passes that choose instructions. If it gives up on the
/// function, reports the operation where it did.
bool reportFailure(MachineFunction &MF, function_ref<bool()> RunPass);

/// The pass with reportFailure.
template <typename Pass> class Reporting : public Pass {
public:
  using Pass::Pass;

  bool runOnMachineFunction(MachineFunction &MF) override {
    return reportFailure(MF, [&] { return Pass::runOnMachineFunction(MF); });
  }
};

/// Gives functions that failed a body that the later passes accept.
FunctionPass *createStandInPass();

} // namespace @ID@
} // namespace llvm

#endif
