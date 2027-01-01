#include "TargetMachine.h"
#include "ABI.h"
#include "InstrInfo.h"
#include "MachineFunctionInfo.h"
#include "Processor.h"
#include "Rules.h"
#include "TargetInfo/TargetInfo.h"
#include "TargetTransformInfo.h"
#include "Unsupported.h"
#include "llvm/Analysis/LoopInfo.h"
#include "llvm/Analysis/OptimizationRemarkEmitter.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/CodeGen/GlobalISel/CSEInfo.h"
#include "llvm/CodeGen/GlobalISel/IRTranslator.h"
#include "llvm/CodeGen/GlobalISel/InstructionSelect.h"
#include "llvm/CodeGen/GlobalISel/Legalizer.h"
#include "llvm/CodeGen/GlobalISel/Localizer.h"
#include "llvm/CodeGen/GlobalISel/RegBankSelect.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/Passes.h"
#include "llvm/CodeGen/TargetLoweringObjectFileImpl.h"
#include "llvm/CodeGen/TargetPassConfig.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/DebugInfo.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/IR/Metadata.h"
#include "llvm/InitializePasses.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/PassRegistry.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/Compiler.h"
#include "llvm/Support/Signals.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/TargetOptions.h"
#include "llvm/Transforms/Utils/LoopUtils.h"

using namespace llvm;

static cl::opt<std::string>
    Again("@NAME@-test-again", cl::Hidden, cl::init("rcflkp"),
          cl::desc("How LLVM may calculate constants again, for a trial"));

bool llvm::@ID@::calculatesAgain(char Way) {
  return StringRef(Again).contains(Way);
}

static cl::opt<bool>
    BufferErrors("@NAME@-test-buffer-errors", cl::Hidden,
                 cl::desc("Write standard error in large pieces, for tests that "
                          "print the machine code"));

/// No text gets lost, also if the compiler crashes: LLVM runs the handlers for
/// that in the order in which they were added, so this one writes what is left
/// after LLVM's own has added the stack. Only the message of a fatal error, which
/// LLVM writes without this stream, can come earlier than the text before it.
static void bufferErrors() {
  static bool IsFirst = true;
  if (IsFirst)
    sys::AddSignalHandler([](void *) { errs().flush(); }, nullptr);
  IsFirst = false;
  errs().SetBufferSize(1 << 16);
}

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
  // LLVM writes each word on its own, which takes most of the time of printing.
  if (BufferErrors)
    bufferErrors();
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

/// Copies a list of hints for a loop to To, without those that ask for vectors, and
/// says there that LLVM must make none. List is the loop's own, one inside it, or
/// null.
void copyScalarHints(LLVMContext &Context, const MDNode *List,
                     SmallVectorImpl<Metadata *> &To) {
  static constexpr StringLiteral ForVectors[] = {
      "llvm.loop.vectorize.", "llvm.loop.interleave.",
      "llvm.loop.isvectorized", "llvm.loop.parallel_accesses"};
  // The lists inside repeat hints of the loop.
  auto Add = [&To](Metadata *Hint) {
    if (!is_contained(To, Hint))
      To.push_back(Hint);
  };
  for (unsigned I = 1, E = List ? List->getNumOperands() : 0; I < E; ++I) {
    auto *Hint = dyn_cast<MDNode>(List->getOperand(I));
    auto *Name = Hint && Hint->getNumOperands() != 0
                     ? dyn_cast_or_null<MDString>(Hint->getOperand(0))
                     : nullptr;
    StringRef Text = Name ? Name->getString() : "";
    if (Text == "llvm.loop.vectorize.followup_all") {
      // Here, Clang puts the other hints of a loop that shall have vectors.
      copyScalarHints(Context, Hint, To);
    } else if (Text.starts_with("llvm.loop.distribute.followup_")) {
      // LLVM can split a loop just before it makes vectors. The new loops get only
      // these hints.
      SmallVector<Metadata *, 4> New = {Name};
      copyScalarHints(Context, Hint, New);
      Add(MDNode::get(Context, New));
    } else if (none_of(ForVectors, [Text](StringRef Prefix) {
                 return Text.starts_with(Prefix);
               })) {
      Add(List->getOperand(I));
    }
  }
  auto *No = ConstantInt::get(Type::getInt32Ty(Context), 0);
  Add(MDNode::get(Context,
                  {MDString::get(Context, "llvm.loop.vectorize.enable"),
                   ConstantAsMetadata::get(No)}));
}

/// Marks every loop as one that LLVM must not turn into vectors or interleave, also
/// if the user asks for it. No rule calculates with vectors, and such a loop could
/// also round a sum differently.
///
/// It runs before LLVM's optimizer, so that a hint has no other effect either, and
/// again before LLVM makes vectors: a loop with two entries, which `goto` can make,
/// is no loop for LLVM until inlining or another pass removes one of them.
struct @ID@KeepLoopsScalarPass : PassInfoMixin<@ID@KeepLoopsScalarPass> {
  PreservedAnalyses run(Function &F, FunctionAnalysisManager &FAM) {
    OptimizationRemarkEmitter ORE(&F);
    for (Loop *L : FAM.getResult<LoopAnalysis>(F).getLoopsInPreorder()) {
      // LLVM says this only about hints that are still there at the end.
      if (hasVectorizeTransformation(L) == TM_ForcedByUser)
        ORE.emit(DiagnosticInfoOptimizationFailure(
                     "transform-warning", "FailedRequestedVectorization",
                     L->getStartLoc(), L->getHeader())
                 << "loop not vectorized: vectors are not supported");
      // The first operand is the list itself, so that each loop has its own.
      SmallVector<Metadata *, 4> Hints = {nullptr};
      copyScalarHints(F.getContext(), L->getLoopID(), Hints);
      MDNode *New = MDNode::getDistinct(F.getContext(), Hints);
      New->replaceOperandWith(0, New);
      L->setLoopID(New);
    }
    return PreservedAnalyses::all();
  }
};

/// Makes the index of a vector element some fixed number if it is undefined.
/// LLVM may access an element early that the program does not use later. It
/// keeps the address inside the vector with an operation on the index, but a
/// proved rule may give any number if an operand is undefined.
void freezeIndex(Instruction &I) {
  if (!isa<ExtractElementInst, InsertElementInst>(I))
    return;
  Use &Index = I.getOperandUse(I.getNumOperands() - 1);
  if (isGuaranteedNotToBeUndefOrPoison(Index))
    return;
  Value *V = Index;
  std::optional<BasicBlock::iterator> Point;
  if (auto *Definition = dyn_cast<Instruction>(V))
    Point = Definition->getInsertionPointAfterDef();
  else if (isa<Argument>(V))
    Point = I.getFunction()->getEntryBlock().getFirstInsertionPt();
  if (!Point) {
    Index = new FreezeInst(V, "", I.getIterator());
    return;
  }
  // One register for all uses is cheaper than a copy for the index.
  auto *Frozen = new FreezeInst(V, "", *Point);
  V->replaceUsesWithIf(Frozen,
                       [&](Use &U) { return U.getUser() != Frozen; });
}

/// Removes the marks of where the lifetime of a stack object begins and ends, so
/// that `StackColoring` gives no two objects the same place.
void removeLifetimeMarkers(MachineFunction &MF) {
  for (MachineBasicBlock &MBB : MF)
    for (MachineInstr &MI : make_early_inc_range(MBB))
      if (MI.isLifetimeMarker())
        MI.eraseFromParent();
}

/// Prepares the IR for this backend, and translates it.
///
/// It leaves out what `-g` adds, also the lines of the source. Debug information is
/// not supported, and later passes could make other code because of it: LLVM's
/// `CSEMIRBuilder::generateCopiesIfRequired` does if an instruction has a line.
/// Errors that need the line must come before this. `!srcloc`, which Clang writes
/// at some calls, stays. So does the description of the function, with its line
/// for `-fstack-usage`.
class @ID@IRTranslator : public IRTranslator {
public:
  using IRTranslator::IRTranslator;

  bool doInitialization(Module &M) override {
    @ID@::checkUnwinding(M);
    return IRTranslator::doInitialization(M);
  }

  bool runOnMachineFunction(MachineFunction &MF) override {
    Function &F = MF.getFunction();
    // Errors about the IR name the line, so they come before it is removed.
    if (!@ID@::checkFeatures(F)) {
      // Later passes could only find consequences of these errors.
      MF.getProperties().setFailedISel();
      return false;
    }
    DISubprogram *Description = F.getSubprogram();
    stripDebugInfo(F);
    F.setSubprogram(Description);
    for (Instruction &I : instructions(F))
      freezeIndex(I);
    // After `longjmp`, a function that calls `setjmp` goes on with the stack as it
    // is then. So a value that it still needs must have a place of its own, which
    // LLVM's passes respect only with this mark. LLVM 23.1.7 sets it for its other
    // instruction selectors, and its main branch also here (pull request 240861).
    // `StackColoring` reads the mark, but still shares places between objects in
    // separate branches (issue 235647). Remove both corrections when LLVM has them.
    bool ReturnsTwice = F.callsFunctionThatReturnsTwice();
    MF.setExposesReturnsTwice(ReturnsTwice);
    bool Changed = IRTranslator::runOnMachineFunction(MF);
    if (ReturnsTwice)
      removeLifetimeMarkers(MF);
    return Changed;
  }
};

class @ID@PassConfig : public TargetPassConfig {
public:
  @ID@PassConfig(@ID@TargetMachine &TM, PassManagerBase &PM)
      : TargetPassConfig(TM, PM) {
    // A loop that also counts an address or another number can then end by comparing
    // that, and needs no counter of its own.
    EnableLoopTermFold = true;
  }

  void addIRPasses() override {
    addPass(createAtomicExpandLegacyPass());
    TargetPassConfig::addIRPasses();
  }

  /// LLVM's TypePromotion: if a calculation with 8 or 16 bits cannot overflow, or if that
  /// changes nothing, it uses a whole register, and needs no instructions that cut it off.
  void addCodeGenPrepare() override {
    if (getOptLevel() != CodeGenOptLevel::None)
      addPass(createTypePromotionLegacyPass());
    TargetPassConfig::addCodeGenPrepare();
  }

  /// LLVM's GlobalMerge: variables that are used together get one address, and the
  /// instructions add the distances. It merges when LLVM initializes the passes, which is
  /// before all passes here run, wherever it is added. With -fdata-sections, a linker
  /// script can look for the section of each variable, so they stay apart.
  bool addPreISel() override {
    if (getOptLevel() != CodeGenOptLevel::None && !TM->getDataSections() &&
        @ID@::processor::CommonOffset > 0)
      addPass(createGlobalMergePass(TM, @ID@::processor::CommonOffset,
                                    /*OnlyOptimizeForSize=*/false,
                                    /*MergeExternalByDefault=*/true));
    return false;
  }

  std::unique_ptr<CSEConfigBase> getCSEConfig() const override {
    return getStandardCSEConfigForOpt(TM->getOptLevel());
  }

  bool addIRTranslator() override {
    addPass(new @ID@::Reporting<@ID@IRTranslator>(getOptLevel()));
    return false;
  }

  void addPreLegalizeMachineIR() override {
    if (getOptLevel() == CodeGenOptLevel::None)
      return;
    addPass(create@ID@PreLegalizerCombinerPass());
    // Where AArch64 has it.
    if (@ID@::calculatesAgain('l'))
      addPass(new Localizer());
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

void @ID@TargetMachine::registerPassBuilderCallbacks(PassBuilder &PB) {
  // Without optimization, LLVM makes no vectors.
  PB.registerPipelineStartEPCallback(
      [](ModulePassManager &MPM, OptimizationLevel Level) {
        if (Level != OptimizationLevel::O0)
          MPM.addPass(createModuleToFunctionPassAdaptor(
              @ID@KeepLoopsScalarPass()));
      });
  PB.registerVectorizerStartEPCallback(
      [](FunctionPassManager &FPM, OptimizationLevel Level) {
        if (Level != OptimizationLevel::O0)
          FPM.addPass(@ID@KeepLoopsScalarPass());
      });
}

TargetTransformInfo
@ID@TargetMachine::getTargetTransformInfo(const Function &F) const {
  return TargetTransformInfo(std::make_unique<@ID@TTIImpl>(this, F));
}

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
