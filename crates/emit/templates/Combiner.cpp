// Applies the rules of @ID@@STAGE@Combiner in Combiner.td.
//
// The generator writes this file twice, for before and after the legalizer.

#include "Combines.h"
#include "MCTargetDesc/InternalError.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "StepCosts.h"
#include "Subtarget.h"
#include "TargetMachine.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/ADT/Twine.h"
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
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/CodeGen/TargetPassConfig.h"
#include "llvm/PassRegistry.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/ErrorHandling.h"
#include <deque>
#include <optional>
#include <string>

#define GET_GICOMBINER_DEPS
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_DEPS

#define DEBUG_TYPE "@NAME@-@STAGE@-combiner"

using namespace llvm;

namespace {

#define GET_GICOMBINER_TYPES
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_TYPES

// The hidden options for tests. See docs/testing.md.
cl::opt<unsigned>
    MaxSteps("@NAME@-test-@STAGE@-steps", cl::Hidden,
             cl::desc("How many rules this pass applies in each function"));
cl::opt<bool> FailsAtLimit("@NAME@-test-@STAGE@-steps-error", cl::Hidden,
                           cl::desc("Stop the compiler at that limit"));

/// How many steps the pass with our rules makes for each operation that a function
/// has at the start. LLVM's rules alone needed at most 0.7 in our C programs.
constexpr unsigned StepsForEachOperation = 7;

/// How many of the last rules the error at the limit names.
constexpr unsigned NamedSteps = 8;

/// Remembers the last rule that LLVM's code asked for. It asks right before it
/// compares a rule, so after a step this is the rule that was applied.
class AskedRules {
  const @ID@@STAGE@CombinerImplRuleConfig &Config;
  mutable unsigned Last = 0;

public:
  explicit AskedRules(const @ID@@STAGE@CombinerImplRuleConfig &Config)
      : Config(Config) {}

  bool isRuleEnabled(unsigned Rule) const {
    Last = Rule;
    return Config.isRuleEnabled(Rule);
  }

  unsigned last() const { return Last; }
};

class @ID@@STAGE@CombinerImpl : public Combiner {
  // TableGen's code uses these names.
  const CombinerHelper Helper;
  const AskedRules RuleConfig;
  const @ID@Subtarget &STI;

  /// How many steps this function gets, if there is a limit.
  const std::optional<unsigned> Limit;
  // The base class wants a constant function, but steps have to be counted.
  mutable unsigned Steps = 0;
  /// See `RuleSelector::combine`.
  mutable SmallVector<const @ID@::Rule *, 0> RandomSteps;
  mutable std::deque<std::string> LastSteps;
  /// What the last step before the limit changed, for the error.
  mutable std::string LastExpression;
  mutable @ID@::StepCosts Costs;

public:
  @ID@@STAGE@CombinerImpl(MachineFunction &MF, CombinerInfo &CInfo,
                          GISelValueTracking &VT, GISelCSEInfo &CSEInfo,
                          const @ID@@STAGE@CombinerImplRuleConfig &RuleConfig,
                          MachineDominatorTree &MDT);

  static const char *getName() { return "@ID@@STAGE@Combiner"; }

  /// Applies one rule to I, if one fits and the limit is not reached. LLVM's
  /// rules come first.
  bool tryCombineAll(MachineInstr &I) const override;

  void checkLastStep() const { Costs.checkLastStep(); }

private:
  /// The same with LLVM's rules and without the limit. TableGen writes it.
  bool tryLLVMRules(MachineInstr &I) const;

  /// Counts a step, and remembers its operation and rule for the error.
  void countStep(StringRef Operation, const Twine &Rule) const;

#define GET_GICOMBINER_CLASS_MEMBERS
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_CLASS_MEMBERS
};

#define GET_GICOMBINER_IMPL
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_IMPL

/// The limit before the legalizer is only for tests: if that pass stops too early,
/// selection can refuse the function, see `tryCombineAll`.
static std::optional<unsigned> limitOf(const MachineFunction &MF) {
  if (MaxSteps.getNumOccurrences())
    return MaxSteps;
  if (@IS_FIRST@)
    return std::nullopt;
  return StepsForEachOperation * MF.getInstructionCount();
}

@ID@@STAGE@CombinerImpl::@ID@@STAGE@CombinerImpl(
    MachineFunction &MF, CombinerInfo &CInfo, GISelValueTracking &VT,
    GISelCSEInfo &CSEInfo,
    const @ID@@STAGE@CombinerImplRuleConfig &RuleConfig,
    MachineDominatorTree &MDT)
    : Combiner(MF, CInfo, &VT, &CSEInfo),
      Helper(Observer, B, /*IsPreLegalize=*/@IS_FIRST@, &VT, &MDT, CInfo.LInfo),
      RuleConfig(RuleConfig), STI(MF.getSubtarget<@ID@Subtarget>()),
      Limit(limitOf(MF)),
      // LLVM's constructor made this object. The base class only names its interface.
      Costs(MF, CSEInfo, &static_cast<GISelObserverWrapper &>(Observer)),
#define GET_GICOMBINER_CONSTRUCTOR_INITS
#include "@ID@Gen@STAGE@Combiner.inc"
#undef GET_GICOMBINER_CONSTRUCTOR_INITS
{
}

void @ID@@STAGE@CombinerImpl::countStep(StringRef Operation,
                                        const Twine &Rule) const {
  ++Steps;
  if (!FailsAtLimit)
    return;
  LastSteps.push_back((Operation + " by " + Rule).str());
  if (LastSteps.size() > NamedSteps)
    LastSteps.pop_front();
}

bool @ID@@STAGE@CombinerImpl::tryCombineAll(MachineInstr &I) const {
  Costs.checkLastStep();
  // LLVM looks again at all that a rule changed, without a limit of its own. So
  // rules that lead back to each other would never end. After the limit the
  // function stays as it is, which means the same. But selection refuses dead
  // copies of undefined vectors. They stay if the limit before the legalizer
  // comes before all such copies are gone, and each can need a step: see
  // `known_error` in crates/cli/tests/mc/combines.rs.
  if (Limit && Steps >= *Limit) {
    if (FailsAtLimit)
      @ID@::internalError("the @STAGE@ combiner reached its limit of " +
                              Twine(*Limit) +
                              " steps. The last rules were: " +
                              join(LastSteps, ", ") + LastExpression,
                          MF.getName());
    return false;
  }
  // Before the step, which can delete I. If no rule applies, this is written again for the
  // next operation.
  if (!@IS_FIRST@ && FailsAtLimit && Limit && Steps + 1 == *Limit)
    LastExpression =
        ".\nThe last rule changed: " + @ID@::describeExpression(I, MF.getRegInfo());
  // The step can delete I.
  StringRef Operation =
      MF.getSubtarget().getInstrInfo()->getName(I.getOpcode());
  // LLVM's rule shift_of_shifted_logic_chain is wrong for shifts that saturate.
  // TODO: Remove this exception with an LLVM that has the correction,
  // https://github.com/llvm/llvm-project/pull/241191. The 23.x releases do not.
  bool Saturates = I.getOpcode() == TargetOpcode::G_USHLSAT ||
                   I.getOpcode() == TargetOpcode::G_SSHLSAT;
  if (!Saturates && tryLLVMRules(I)) {
    // LLVM keeps the names of its rules only in comments of the file that
    // TableGen writes, beside these numbers.
    countStep(Operation, "LLVM's rule " + Twine(RuleConfig.last()));
    return true;
  }
  if (@IS_FIRST@)
    return false;
  const char *Rule =
      @ID@::applyCombineRule(I, B, Helper, *CSEInfo, Costs, RandomSteps);
  if (Rule)
    countStep(Operation, "the rule " + Twine(Rule));
  return Rule;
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
  bool HasChanged = Impl.combineMachineInstrs();
  Impl.checkLastStep();
  return HasChanged;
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
