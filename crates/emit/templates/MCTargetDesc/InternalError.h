#ifndef LLVM_LIB_TARGET_@ID@_MCTARGETDESC_INTERNALERROR_H
#define LLVM_LIB_TARGET_@ID@_MCTARGETDESC_INTERNALERROR_H

#include "llvm/ADT/StringRef.h"
#include "llvm/ADT/Twine.h"

namespace llvm::@ID@ {

/// Stops with a message about a mistake in this compiler, and asks for a report.
/// Function is what it was compiling, if that is known. For what a program must
/// not use, see Unsupported.h.
[[noreturn]] void internalError(const Twine &Problem, StringRef Function = "");

} // namespace llvm::@ID@

#endif
