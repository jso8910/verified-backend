#ifndef LLVM_LIB_TARGET_@ID@_TARGETMACHINE_H
#define LLVM_LIB_TARGET_@ID@_TARGETMACHINE_H

#include "Subtarget.h"
#include "llvm/CodeGen/CodeGenTargetMachineImpl.h"
#include "llvm/Support/Allocator.h"
#include <memory>
#include <optional>

namespace llvm {

class FunctionPass;
class PassRegistry;

void initialize@ID@AsmPrinterPass(PassRegistry &);
void initialize@ID@PreLegalizerCombinerPass(PassRegistry &);
FunctionPass *create@ID@PreLegalizerCombinerPass();
void initialize@ID@PostLegalizerCombinerPass(PassRegistry &);
FunctionPass *create@ID@PostLegalizerCombinerPass();
void initialize@ID@WordPlacementPass(PassRegistry &);
FunctionPass *create@ID@WordPlacementPass();
void initialize@ID@ExpandBranchesPass(PassRegistry &);
FunctionPass *create@ID@ExpandBranchesPass();
void initialize@ID@DelaySlotFillerPass(PassRegistry &);
FunctionPass *create@ID@DelaySlotFillerPass();

class @ID@TargetMachine : public CodeGenTargetMachineImpl {
  std::unique_ptr<TargetLoweringObjectFile> TLOF;
  @ID@Subtarget Subtarget;
  bool WantsPositionIndependent;

public:
  @ID@TargetMachine(const Target &T, const Triple &TT, StringRef CPU,
                    StringRef FS, const TargetOptions &Options,
                    std::optional<Reloc::Model> RM,
                    std::optional<CodeModel::Model> CM, CodeGenOptLevel OL,
                    bool JIT);
  ~@ID@TargetMachine() override;

  const @ID@Subtarget *getSubtargetImpl(const Function &) const override {
    return &Subtarget;
  }

  /// Whether the user asked for position-independent code. It is an error, so the
  /// passes see static code.
  bool wantsPositionIndependent() const { return WantsPositionIndependent; }

  TargetTransformInfo getTargetTransformInfo(const Function &F) const override;

  void registerPassBuilderCallbacks(PassBuilder &PB) override;

  TargetPassConfig *createPassConfig(PassManagerBase &PM) override;

  MachineFunctionInfo *
  createMachineFunctionInfo(BumpPtrAllocator &Allocator, const Function &F,
                            const TargetSubtargetInfo *STI) const override;

  TargetLoweringObjectFile *getObjFileLowering() const override {
    return TLOF.get();
  }
};

} // namespace llvm

#endif
