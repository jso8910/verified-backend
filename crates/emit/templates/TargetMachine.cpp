#include "TargetMachine.h"
#include "ABI.h"
#include "MachineFunctionInfo.h"
#include "Rules.h"
#include "TargetInfo/TargetInfo.h"
#include "llvm/Analysis/OptimizationRemarkEmitter.h"
#include "llvm/CodeGen/GlobalISel/CSEInfo.h"
#include "llvm/CodeGen/GlobalISel/IRTranslator.h"
#include "llvm/CodeGen/GlobalISel/InstructionSelect.h"
#include "llvm/CodeGen/GlobalISel/Legalizer.h"
#include "llvm/CodeGen/GlobalISel/RegBankSelect.h"
#include "llvm/CodeGen/Passes.h"
#include "llvm/CodeGen/TargetLoweringObjectFileImpl.h"
#include "llvm/CodeGen/TargetPassConfig.h"
#include "llvm/IR/DebugInfo.h"
#include "llvm/InitializePasses.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/PassRegistry.h"
#include "llvm/Support/Compiler.h"
#include "llvm/Support/ErrorHandling.h"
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
          RM.value_or(Reloc::Static),
          getEffectiveCodeModel(CM, CodeModel::Small), OL),
      TLOF(std::make_unique<TargetLoweringObjectFileELF>()),
      Subtarget(TT, CPU, FS, *this) {
  if (getRelocationModel() != Reloc::Static)
    reportFatalUsageError("position-independent code is not supported");
  initAsmInfo();
  setGlobalISel(true);
  setFastISel(false);
  setO0WantsFastISel(false);
  setGlobalISelAbort(GlobalISelAbortMode::Enable);
  @ID@::maybeTestRules();
}

@ID@TargetMachine::~@ID@TargetMachine() = default;

namespace {

/// Leaves out what `-g` adds, also the lines of the source. Debug information is
/// not supported, and later passes could make other code because of it: LLVM's
/// `CSEMIRBuilder::generateCopiesIfRequired` does if an instruction has a line.
/// Errors that need the line must come before this. Those about inline assembly
/// have it in `!srcloc`, which stays.
class @ID@IRTranslator : public IRTranslator {
public:
  using IRTranslator::IRTranslator;

  bool runOnMachineFunction(MachineFunction &MF) override {
    stripDebugInfo(MF.getFunction());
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
    addPass(new @ID@IRTranslator(getOptLevel()));
    return false;
  }

  void addPreLegalizeMachineIR() override {
    if (getOptLevel() != CodeGenOptLevel::None)
      addPass(create@ID@PreLegalizerCombinerPass());
  }

  bool addLegalizeMachineIR() override {
    addPass(new Legalizer());
    return false;
  }

  void addPreRegBankSelect() override {
    if (getOptLevel() != CodeGenOptLevel::None)
      addPass(create@ID@PostLegalizerCombinerPass());
  }

  bool addRegBankSelect() override {
    addPass(new RegBankSelect());
    return false;
  }

  bool addGlobalInstructionSelect() override {
    addPass(new InstructionSelect(getOptLevel()));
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
