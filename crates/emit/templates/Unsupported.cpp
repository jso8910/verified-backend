// Errors about programs that use something that this compiler does not support.

#include "Unsupported.h"
#include "MCTargetDesc/InternalError.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "llvm/ADT/FloatingPointMode.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineFunctionPass.h"
#include "llvm/CodeGen/MachineInstrBuilder.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/IR/DiagnosticHandler.h"
#include "llvm/IR/Function.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/IR/InstrTypes.h"
#include "llvm/IR/LLVMContext.h"
#include "llvm/IR/Module.h"
#include <memory>
#include <string>
#include <utility>

using namespace llvm;

void llvm::@ID@::reportUnsupported(const Function &F, const Twine &Message,
                                   const DiagnosticLocation &Where) {
  F.getContext().diagnose(DiagnosticInfoUnsupported(F, Message, Where));
}

void llvm::@ID@::checkFeatures(const Function &F) {
  auto Refuse = [&](bool IsUsed, const Twine &What) {
    if (IsUsed)
      reportUnsupported(F, What + " is not supported");
  };
  Refuse(F.hasStackProtectorFnAttr(), "-fstack-protector");
  Refuse(F.hasFnAttribute(Attribute::SpeculativeLoadHardening),
         "speculative load hardening");
  Refuse(F.hasFnAttribute(Attribute::SafeStack), "-fsanitize=safe-stack");
  Refuse(F.hasFnAttribute("split-stack"), "-fsplit-stack");
  Refuse(F.hasFnAttribute("stackrealign"), "-mstackrealign");
  StringRef Cleared =
      F.getFnAttribute("zero-call-used-regs").getValueAsString();
  Refuse(!Cleared.empty() && Cleared != "skip",
         "the attribute zero_call_used_regs");
  Refuse(F.hasFnAttribute("target-features") || F.hasFnAttribute("target-cpu"),
         "the attribute target");
  // The functions for floating point do not look at this setting.
  if (F.getDenormalFPEnv() != DenormalFPEnv::getDefault())
    reportUnsupported(F, "treating denormal numbers as zero is not supported, "
                         "because they are always kept (-fdenormal-fp-math)");
  for (const Instruction &I : instructions(F))
    if (auto *Call = dyn_cast<CallBase>(&I); Call && Call->isInlineAsm())
      reportUnsupported(F, "inline assembly is not supported", I.getDebugLoc());
}

void llvm::@ID@::checkUnwinding(const Module &M) {
  for (const Function &Unwinder : M) {
    if (!Unwinder.getName().starts_with("_Unwind_"))
      continue;
    std::string Message = (Unwinder.getName() + " is not supported, because "
                           "the tables for unwinding the stack are missing")
                              .str();
    SmallPtrSet<const User *, 8> Seen;
    SmallVector<const User *, 8> Users(Unwinder.users());
    while (!Users.empty()) {
      const User *U = Users.pop_back_val();
      if (!Seen.insert(U).second)
        continue;
      if (auto *I = dyn_cast<Instruction>(U))
        reportUnsupported(*I->getFunction(), Message, I->getDebugLoc());
      else if (isa<GlobalValue>(U))
        M.getContext().diagnose(DiagnosticInfoGeneric(
            "in " + U->getName() + ": " + Message, DS_Error));
      else
        append_range(Users, U->users());
    }
  }
}

namespace {

/// Keeps the remark in which a pass says why it gave up.
class FailureListener : public DiagnosticHandler {
  const MachineFunction &MF;
  DiagnosticHandler *Outer;

public:
  std::string Message;
  DiagnosticLocation Where;

  FailureListener(const MachineFunction &MF, DiagnosticHandler *Outer)
      : MF(MF), Outer(Outer) {}

  bool handleDiagnostics(const DiagnosticInfo &DI) override {
    auto *Remark = dyn_cast<DiagnosticInfoOptimizationBase>(&DI);
    if (Remark && MF.getProperties().hasFailedISel() && Message.empty()) {
      Message = Remark->getMsg();
      Where = Remark->getLocation();
      return true;
    }
    return Outer && Outer->handleDiagnostics(DI);
  }

  /// Only then do the remarks have the operation. The outer handler still
  /// chooses which others the user sees.
  bool isMissedOptRemarkEnabled(StringRef) const override { return true; }
};

class StandIn : public MachineFunctionPass {
public:
  static char ID;

  StandIn() : MachineFunctionPass(ID) {}

  StringRef getPassName() const override { return "@ID@ Stand-In"; }

  bool runOnMachineFunction(MachineFunction &MF) override {
    // LLVM has emptied those that failed.
    if (!MF.empty())
      return false;
    MachineBasicBlock *MBB =
        MF.CreateMachineBasicBlock(&MF.getFunction().getEntryBlock());
    MF.push_back(MBB);
    const TargetInstrInfo &TII = *MF.getSubtarget().getInstrInfo();
    BuildMI(MBB, DebugLoc(), TII.get(@ID@::RETURN));
    return true;
  }
};

char StandIn::ID = 0;

} // namespace

bool llvm::@ID@::reportFailure(MachineFunction &MF,
                               function_ref<bool()> RunPass) {
  if (MF.getProperties().hasFailedISel())
    return RunPass();
  const Function &F = MF.getFunction();
  LLVMContext &Context = F.getContext();
  std::unique_ptr<DiagnosticHandler> Outer = Context.getDiagnosticHandler();
  auto Owned = std::make_unique<FailureListener>(MF, Outer.get());
  FailureListener &Listener = *Owned;
  Context.setDiagnosticHandler(std::move(Owned));
  bool Changed = RunPass();
  bool HasErrors = Listener.HasErrors;
  std::string Message = std::move(Listener.Message);
  DiagnosticLocation Where = Listener.Where;
  if (Outer && HasErrors)
    Outer->HasErrors = true;
  // LLVM does not say whether the filters were on. All handlers of Clang, LLD
  // and llc give the same messages with them.
  Context.setDiagnosticHandler(std::move(Outer), /*RespectFilters=*/true);

  // An error that is reported already explains the failure better.
  if (!MF.getProperties().hasFailedISel() || HasErrors)
    return Changed;
  StringRef Reason = Message;
  if (!Reason.starts_with("unable to ") && !Reason.starts_with("cannot select"))
    internalError(Message, F.getName());
  if (Reason.contains(": "))
    Reason = Reason.split(": ").second;
  reportUnsupported(F, "this operation is not supported: " + Reason, Where);
  return Changed;
}

FunctionPass *llvm::@ID@::createStandInPass() { return new StandIn(); }
