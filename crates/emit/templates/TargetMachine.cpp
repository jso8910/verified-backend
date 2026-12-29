#include "TargetMachine.h"
#include "ABI.h"
#include "MachineFunctionInfo.h"
#include "Rules.h"
#include "TargetInfo/TargetInfo.h"
#include "Unsupported.h"
#include "llvm/Analysis/OptimizationRemarkEmitter.h"
#include "llvm/CodeGen/GlobalISel/CSEInfo.h"
#include "llvm/CodeGen/GlobalISel/IRTranslator.h"
#include "llvm/CodeGen/GlobalISel/InstructionSelect.h"
#include "llvm/CodeGen/GlobalISel/Legalizer.h"
#include "llvm/CodeGen/GlobalISel/RegBankSelect.h"
#include "llvm/CodeGen/Passes.h"
#include "llvm/CodeGen/TargetLoweringObjectFileImpl.h"
#include "llvm/CodeGen/TargetPassConfig.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/InitializePasses.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/PassRegistry.h"
#include "llvm/Support/Compiler.h"
#include "llvm/Target/TargetOptions.h"

using namespace llvm;

@ID@TargetMachine::@ID@TargetMachine(const Target &T, const Triple &TT,
                                     StringRef CPU, StringRef FS,
                                     const TargetOptions &Options,
                                     std::optional<Reloc::Model> RM,
                                     std::optional<CodeModel::Model> CM,
                                     CodeGenOptLevel OL, bool JIT)
    : CodeGenTargetMachineImpl(
          T, TT.computeDataLayout(), TT, CPU, FS, Options,
          Reloc::Static,
          getEffectiveCodeModel(CM, CodeModel::Small), OL),
      TLOF(std::make_unique<TargetLoweringObjectFileELF>()),
      Subtarget(TT, CPU, FS, *this),
      WantsPositionIndependent(RM && *RM != Reloc::Static) {
  initAsmInfo();
  setGlobalISel(true);
  setFastISel(false);
  setO0WantsFastISel(false);
  // LLVM would stop as if it had crashed. Reporting makes normal errors.
  setGlobalISelAbort(GlobalISelAbortMode::Disable);
  @ID@::maybeTestRules();
}

@ID@TargetMachine::~@ID@TargetMachine() = default;

namespace {

/// Leaves out what `-g` says about variables. Debug information is not
/// supported, and passes could otherwise make other code because of it. The
/// lines of the source stay, for error messages.
class @ID@IRTranslator : public IRTranslator {
public:
  using IRTranslator::IRTranslator;

  bool doInitialization(Module &M) override {
    @ID@::checkUnwinding(M);
    return IRTranslator::doInitialization(M);
  }

  bool runOnMachineFunction(MachineFunction &MF) override {
    if (!@ID@::checkFeatures(MF.getFunction())) {
      // Later passes could only find consequences of these errors.
      MF.getProperties().setFailedISel();
      return false;
    }
    for (Instruction &I : instructions(MF.getFunction()))
      I.dropDbgRecords();
    return IRTranslator::runOnMachineFunction(MF);
  }
};

class @ID@PassConfig : public TargetPassConfig {
public:
  @ID@PassConfig(@ID@TargetMachine &TM, PassManagerBase &PM)
      : TargetPassConfig(TM, PM) {}

  void addIRPasses() override {
    addPass(createAtomicExpandLegacyPass());
    TargetPassConfig::addIRPasses();
  }

  std::unique_ptr<CSEConfigBase> getCSEConfig() const override {
    return getStandardCSEConfigForOpt(TM->getOptLevel());
  }

  bool addIRTranslator() override {
    addPass(new @ID@::Reporting<@ID@IRTranslator>(getOptLevel()));
    return false;
  }

  void addPreLegalizeMachineIR() override {
    if (getOptLevel() != CodeGenOptLevel::None)
      addPass(create@ID@PreLegalizerCombinerPass());
  }

  bool addLegalizeMachineIR() override {
    addPass(new @ID@::Reporting<Legalizer>());
    return false;
  }

  void addPreRegBankSelect() override {
    if (getOptLevel() != CodeGenOptLevel::None)
      addPass(create@ID@PostLegalizerCombinerPass());
  }

  bool addRegBankSelect() override {
    addPass(new @ID@::Reporting<RegBankSelect>());
    return false;
  }

  bool addGlobalInstructionSelect() override {
    addPass(new @ID@::Reporting<InstructionSelect>(getOptLevel()));
    return false;
  }

  /// LLVM's place for another way to select what failed. Here that is an error.
  bool addInstSelector() override {
    addPass(@ID@::createStandInPass());
    return false;
  }

  void addPreEmitPass() override {
    addPass(create@ID@WordPlacementPass());
    addPass(&BranchRelaxationPassID);
  }

  void addPreEmitPass2() override {
    addPass(create@ID@ExpandBranchesPass());
    if (@ID@::HasDelaySlots)
      addPass(create@ID@DelaySlotFillerPass());
  }
};

} // namespace

TargetPassConfig *@ID@TargetMachine::createPassConfig(PassManagerBase &PM) {
  return new @ID@PassConfig(*this, PM);
}

MachineFunctionInfo *@ID@TargetMachine::createMachineFunctionInfo(
    BumpPtrAllocator &Allocator, const Function &F,
    const TargetSubtargetInfo *STI) const {
  return MachineFunctionInfo::create<@ID@MachineFunctionInfo>(Allocator, F,
                                                               STI);
}

extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@Target() {
  RegisterTargetMachine<@ID@TargetMachine> X(get@ID@Target());
  PassRegistry &PR = *PassRegistry::getPassRegistry();
  initializeGlobalISel(PR);
  initialize@ID@AsmPrinterPass(PR);
  initialize@ID@PreLegalizerCombinerPass(PR);
  initialize@ID@PostLegalizerCombinerPass(PR);
  initialize@ID@WordPlacementPass(PR);
  initialize@ID@ExpandBranchesPass(PR);
  initialize@ID@DelaySlotFillerPass(PR);
}
