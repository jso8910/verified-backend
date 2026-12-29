// Applies the rules of @ID@@STAGE@Combiner in Combiner.td.
//
// The generator writes this file twice, for before and after the legalizer.

#include "MCTargetDesc/MCTargetDesc.h"
#include "Subtarget.h"
#include "TargetMachine.h"
#include "llvm/CodeGen/GlobalISel/CSEInfo.h"
#include "llvm/CodeGen/GlobalISel/Combiner.h"
#include "llvm/CodeGen/GlobalISel/CombinerHelper.h"
#include "llvm/CodeGen/GlobalISel/CombinerInfo.h"
#include "llvm/CodeGen/GlobalISel/GIMatchTableExecutorImpl.h"
#include "llvm/CodeGen/GlobalISel/GISelValueTracking.h"
#include "llvm/CodeGen/GlobalISel/MIPatternMatch.h"
#include "llvm/CodeGen/MachineDominators.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/TargetPassConfig.h"
#include "llvm/PassRegistry.h"
#include "llvm/Support/ErrorHandling.h"

#define GET_GICOMBINER_DEPS
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_DEPS

#define DEBUG_TYPE "@NAME@-@STAGE@-combiner"

using namespace llvm;

namespace {

#define GET_GICOMBINER_TYPES
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_TYPES

class @ID@@STAGE@CombinerImpl : public Combiner {
  // TableGen's code uses these names.
  const CombinerHelper Helper;
  const @ID@@STAGE@CombinerImplRuleConfig &RuleConfig;
  const @ID@Subtarget &STI;

public:
  @ID@@STAGE@CombinerImpl(MachineFunction &MF, CombinerInfo &CInfo,
                          GISelValueTracking &VT, GISelCSEInfo &CSEInfo,
                          const @ID@@STAGE@CombinerImplRuleConfig &RuleConfig,
                          MachineDominatorTree &MDT);

  static const char *getName() { return "@ID@@STAGE@Combiner"; }

  bool tryCombineAll(MachineInstr &I) const override;

private:
  bool tryCombineAllImpl(MachineInstr &I) const;

#define GET_GICOMBINER_CLASS_MEMBERS
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_CLASS_MEMBERS
};

#define GET_GICOMBINER_IMPL
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_IMPL

@ID@@STAGE@CombinerImpl::@ID@@STAGE@CombinerImpl(
    MachineFunction &MF, CombinerInfo &CInfo, GISelValueTracking &VT,
    GISelCSEInfo &CSEInfo,
    const @ID@@STAGE@CombinerImplRuleConfig &RuleConfig,
    MachineDominatorTree &MDT)
    : Combiner(MF, CInfo, &VT, &CSEInfo),
      Helper(Observer, B, /*IsPreLegalize=*/@IS_FIRST@, &VT, &MDT, CInfo.LInfo),
      RuleConfig(RuleConfig), STI(MF.getSubtarget<@ID@Subtarget>()),
#define GET_GICOMBINER_CONSTRUCTOR_INITS
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_CONSTRUCTOR_INITS
{
}

/// Only because of a bug in LLVM 23: its rule shift_of_shifted_logic_chain is
/// wrong for shifts that saturate. LLVM fixed it in pull request 241191, so this
/// function can go away with a version that has the fix.
bool @ID@@STAGE@CombinerImpl::tryCombineAll(MachineInstr &I) const {
  if (I.getOpcode() == TargetOpcode::G_USHLSAT ||
      I.getOpcode() == TargetOpcode::G_SSHLSAT)
    return false;
  return tryCombineAllImpl(I);
}

class @ID@@STAGE@Combiner : public MachineFunctionPass {
  @ID@@STAGE@CombinerImplRuleConfig RuleConfig;

public:
  static char ID;

  @ID@@STAGE@Combiner() : MachineFunctionPass(ID) {
    if (!RuleConfig.parseCommandLineOption())
      reportFatalUsageError("unknown combining rule");
  }

  StringRef getPassName() const override { return "@ID@ @STAGE@ Combiner"; }

  void getAnalysisUsage(AnalysisUsage &AU) const override {
    AU.setPreservesCFG();
    AU.addRequired<TargetPassConfig>();
    AU.addRequired<GISelValueTrackingAnalysisLegacy>();
    AU.addPreserved<GISelValueTrackingAnalysisLegacy>();
    AU.addRequired<MachineDominatorTreeWrapperPass>();
    AU.addPreserved<MachineDominatorTreeWrapperPass>();
    AU.addRequired<GISelCSEAnalysisWrapperPass>();
    AU.addPreserved<GISelCSEAnalysisWrapperPass>();
    getSelectionDAGFallbackAnalysisUsage(AU);
    MachineFunctionPass::getAnalysisUsage(AU);
  }

  bool runOnMachineFunction(MachineFunction &MF) override;
};

} // namespace

bool @ID@@STAGE@Combiner::runOnMachineFunction(MachineFunction &MF) {
  const Function &F = MF.getFunction();
  if (MF.getProperties().hasFailedISel() || skipFunction(F))
    return false;
  auto &CSE = getAnalysis<GISelCSEAnalysisWrapperPass>().getCSEWrapper();
  auto &Config = getAnalysis<TargetPassConfig>();
  CombinerInfo CInfo(/*AllowIllegalOps=*/@IS_FIRST@,
                     /*ShouldLegalizeIllegal=*/false,
                     MF.getSubtarget().getLegalizerInfo(), /*OptEnabled=*/true,
                     F.hasOptSize(), F.hasMinSize());
  // One pass that looks again at what it changed, as in LLVM's other targets.
  CInfo.MaxIterations = 1;
  CInfo.ObserverLvl = CombinerInfo::ObserverLevel::SinglePass;
  @ID@@STAGE@CombinerImpl Impl(
      MF, CInfo, getAnalysis<GISelValueTrackingAnalysisLegacy>().get(MF),
      CSE.get(Config.getCSEConfig()), RuleConfig,
      getAnalysis<MachineDominatorTreeWrapperPass>().getDomTree());
  return Impl.combineMachineInstrs();
}

char @ID@@STAGE@Combiner::ID = 0;

INITIALIZE_PASS_BEGIN(@ID@@STAGE@Combiner, DEBUG_TYPE,
                      "@ID@ @STAGE@ Combiner", false, false)
INITIALIZE_PASS_DEPENDENCY(TargetPassConfig)
INITIALIZE_PASS_DEPENDENCY(GISelValueTrackingAnalysisLegacy)
INITIALIZE_PASS_DEPENDENCY(MachineDominatorTreeWrapperPass)
INITIALIZE_PASS_DEPENDENCY(GISelCSEAnalysisWrapperPass)
INITIALIZE_PASS_END(@ID@@STAGE@Combiner, DEBUG_TYPE, "@ID@ @STAGE@ Combiner",
                    false, false)

FunctionPass *llvm::create@ID@@STAGE@CombinerPass() {
  return new @ID@@STAGE@Combiner();
}
