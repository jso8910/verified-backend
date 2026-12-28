// Stands in for a code generator. Instead of assembly or an object, it writes
// facts about the target that scripts/check-llvm-patch.sh compares.

#include "llvm/Target/TargetMachine.h"
#include "TargetInfo/TargetInfo.h"
#include "llvm/IR/LegacyPassManager.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/RuntimeLibcalls.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Pass.h"

#define GET_REGINFO_ENUM
#include "@ID@GenRegisterInfo.inc"

using namespace llvm;

namespace {
class ReportPass : public ModulePass {
  raw_pwrite_stream &OS;

public:
  static char ID;
  ReportPass(raw_pwrite_stream &OS) : ModulePass(ID), OS(OS) {}

  bool runOnModule(Module &M) override {
    OS << "target @ID@\n";
    OS << "registers " << @ID@::NUM_TARGET_REGS - 1 << "\n";
    RTLIB::RuntimeLibcallsInfo Libcalls(M.getTargetTriple());
    for (RTLIB::LibcallImpl Impl : RTLIB::libcall_impls())
      if (Libcalls.isAvailable(Impl))
        OS << "libcall " << Libcalls.getLibcallImplName(Impl) << "\n";
    return false;
  }
};
char ReportPass::ID = 0;

class DummyTargetMachine : public TargetMachine {
public:
  DummyTargetMachine(const Target &T, const Triple &TT, StringRef CPU,
                     StringRef FS, const TargetOptions &Options,
                     std::optional<Reloc::Model>,
                     std::optional<CodeModel::Model>, CodeGenOptLevel, bool)
      : TargetMachine(T, TT.computeDataLayout(), TT, CPU, FS, Options) {}

  bool addPassesToEmitFile(PassManagerBase &PM, raw_pwrite_stream &Out,
                           raw_pwrite_stream *, CodeGenFileType, bool,
                           MachineModuleInfoWrapperPass *) override {
    PM.add(new ReportPass(Out));
    return false;
  }
};
} // namespace

extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@Target() {
  RegisterTargetMachine<DummyTargetMachine> X(get@ID@Target());
}
