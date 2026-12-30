#include "InternalError.h"
#include "llvm/Config/llvm-config.h"
#include "llvm/Support/ErrorHandling.h"

using namespace llvm;

void llvm::@ID@::internalError(const Twine &Problem, StringRef Function) {
  std::string Place;
  if (!Function.empty())
    Place = (" in function '" + Function + "'").str();
  // This also removes the output files that LLVM has begun.
  reportFatalInternalError(
      "internal check failed" + Twine(Place) + ": " + Problem +
      ".\nThis is a bug in the compiler backend, not in your program. No "
      "output was written.\nPlease report it at "
      "@BUG_REPORT_URL@, with this message, the command line, and if possible a "
      "small program that shows it.\nTarget: @NAME@, verified-backend "
      "@VERSION@, LLVM " LLVM_VERSION_STRING);
}
