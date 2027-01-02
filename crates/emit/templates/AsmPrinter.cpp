#include "ABI.h"
#include "Idioms.h"
#include "MCTargetDesc/Forms.h"
#include "MCTargetDesc/InternalError.h"
#include "MCTargetDesc/MCTargetDesc.h"
#include "Marks.h"
#include "TargetInfo/TargetInfo.h"
#include "TargetMachine.h"
#include "llvm/ADT/Twine.h"
#include "llvm/CodeGen/AsmPrinter.h"
#include "llvm/CodeGen/MachineBasicBlock.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineInstr.h"
#include "llvm/CodeGen/MachineOperand.h"
#include "llvm/CodeGen/TargetInstrInfo.h"
#include "llvm/CodeGen/TargetSubtargetInfo.h"
#include "llvm/IR/DebugInfoMetadata.h"
#include "llvm/IR/DiagnosticInfo.h"
#include "llvm/IR/Module.h"
#include "llvm/MC/MCContext.h"
#include "llvm/MC/MCExpr.h"
#include "llvm/MC/MCInst.h"
#include "llvm/MC/MCStreamer.h"
#include "llvm/MC/MCSymbol.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/PassRegistry.h"
#include "llvm/Support/Compiler.h"

using namespace llvm;

namespace {

class @ID@AsmPrinter : public AsmPrinter {
public:
  static char ID;

  @ID@AsmPrinter(TargetMachine &TM, std::unique_ptr<MCStreamer> Streamer)
      : AsmPrinter(TM, std::move(Streamer), ID) {}

  StringRef getPassName() const override { return "@ID@ Assembly Printer"; }

  bool doInitialization(Module &M) override;
  bool doFinalization(Module &M) override;
  bool runOnMachineFunction(MachineFunction &MF) override {
    Marks = @ID@::takeMarks(MF);
    return AsmPrinter::runOnMachineFunction(MF);
  }
  void emitFunctionBodyStart() override;
  void emitInstruction(const MachineInstr *MI) override;

private:
  void emitWord(const MachineInstr &MI);
  void lowerMachineInstr(const MachineInstr &MI, MCInst &OutMI) const;
  bool lowerOperand(const MachineOperand &MO, MCOperand &MCOp) const;
  MCOperand lowerSymbolOperand(const MachineOperand &MO,
                               const MCSymbol *Sym) const;

  DenseMap<const MachineInstr *, std::string> Marks;
};

} // namespace

MCOperand @ID@AsmPrinter::lowerSymbolOperand(const MachineOperand &MO,
                                             const MCSymbol *Sym) const {
  const MCExpr *Expr = MCSymbolRefExpr::create(Sym, OutContext);
  if (!MO.isJTI() && !MO.isMBB() && MO.getOffset() != 0) {
    Expr = MCBinaryExpr::createAdd(
        Expr, MCConstantExpr::create(MO.getOffset(), OutContext), OutContext);
  }
  unsigned Specifier = MO.getTargetFlags();
  if (Specifier != 0) {
    if (Specifier > @ID@::operators().size())
      @ID@::internalError("unknown relocation operator target flag",
                          MF->getName());
    Expr = MCSpecifierExpr::create(Expr, Specifier, OutContext);
  }
  return MCOperand::createExpr(Expr);
}

bool @ID@AsmPrinter::lowerOperand(const MachineOperand &MO,
                                  MCOperand &MCOp) const {
  switch (MO.getType()) {
  case MachineOperand::MO_Register:
    if (MO.isImplicit())
      return false;
    MCOp = MCOperand::createReg(MO.getReg());
    return true;
  case MachineOperand::MO_Immediate:
    MCOp = MCOperand::createImm(MO.getImm());
    return true;
  case MachineOperand::MO_MachineBasicBlock:
    MCOp = lowerSymbolOperand(MO, MO.getMBB()->getSymbol());
    return true;
  case MachineOperand::MO_GlobalAddress:
    MCOp = lowerSymbolOperand(MO, getSymbol(MO.getGlobal()));
    return true;
  case MachineOperand::MO_ExternalSymbol:
    MCOp = lowerSymbolOperand(MO, GetExternalSymbolSymbol(MO.getSymbolName()));
    return true;
  case MachineOperand::MO_BlockAddress:
    MCOp = lowerSymbolOperand(MO, GetBlockAddressSymbol(MO.getBlockAddress()));
    return true;
  case MachineOperand::MO_JumpTableIndex:
    MCOp = lowerSymbolOperand(MO, GetJTISymbol(MO.getIndex()));
    return true;
  case MachineOperand::MO_ConstantPoolIndex:
    MCOp = lowerSymbolOperand(MO, GetCPISymbol(MO.getIndex()));
    return true;
  case MachineOperand::MO_MCSymbol:
    MCOp = lowerSymbolOperand(MO, MO.getMCSymbol());
    return true;
  case MachineOperand::MO_RegisterMask:
  case MachineOperand::MO_Metadata:
  case MachineOperand::MO_CFIIndex:
  case MachineOperand::MO_DbgInstrRef:
    return false;
  default:
    @ID@::internalError("unsupported kind of operand in @ID@AsmPrinter",
                        MF->getName());
  }
}

void @ID@AsmPrinter::lowerMachineInstr(const MachineInstr &MI,
                                       MCInst &OutMI) const {
  if (!@ID@::formOf(MI.getOpcode())) {
    StringRef Name = MF->getSubtarget().getInstrInfo()->getName(MI.getOpcode());
    @ID@::internalError("pseudo-instruction reached @ID@AsmPrinter: " + Name,
                        MF->getName());
  }
  // Target.td orders each form's explicit operands identically to Forms.h.
  OutMI.setOpcode(MI.getOpcode());
  for (const MachineOperand &MO : MI.operands()) {
    MCOperand MCOp;
    if (lowerOperand(MO, MCOp))
      OutMI.addOperand(MCOp);
  }
}

void @ID@AsmPrinter::emitWord(const MachineInstr &MI) {
  OutStreamer->emitValueToAlignment(Align(4));
  OutStreamer->emitLabel(MI.getOperand(0).getMCSymbol());
  MCOperand Value;
  lowerOperand(MI.getOperand(1), Value);
  if (Value.isImm())
    OutStreamer->emitIntValue(uint32_t(Value.getImm()), 4);
  else
    OutStreamer->emitValue(Value.getExpr(), 4);
}

/// Reports what the code would otherwise silently do without.
bool @ID@AsmPrinter::doInitialization(Module &M) {
  auto Refuse = [&](bool IsUsed, const Twine &What) {
    if (IsUsed)
      M.getContext().diagnose(
          DiagnosticInfoGeneric(What + " is not supported", DS_Error));
  };
  Refuse(static_cast<const @ID@TargetMachine &>(TM).wantsPositionIndependent(),
         "position-independent code");
  Refuse(TM.Options.Hotpatch, "-fms-hotpatch");
  Refuse(M.getOverrideStackAlignment() != 0, "-mstack-alignment");
  // Clang warns itself, because -Werror would make an error of this warning.
  if (!M.getNamedMetadata("vb.clang.warns") &&
      any_of(M.debug_compile_units(), [](const DICompileUnit *Unit) {
        return Unit->getEmissionKind() != DICompileUnit::NoDebug;
      }))
    M.getContext().diagnose(DiagnosticInfoGeneric(
        "debug information is not supported, and left out", DS_Warning));
  return AsmPrinter::doInitialization(M);
}

/// Reports thread-local variables. Some of LLVM's passes for sanitizers add
/// them late, so this must come after all functions. They can also declare one
/// that nothing uses.
bool @ID@AsmPrinter::doFinalization(Module &M) {
  for (const GlobalVariable &Variable : M.globals())
    if (Variable.isThreadLocal() &&
        !(Variable.isDeclaration() && Variable.use_empty()))
      M.getContext().diagnose(DiagnosticInfoGeneric(
          "thread-local variables are not supported: " + Variable.getName(),
          DS_Error));
  return AsmPrinter::doFinalization(M);
}

/// The symbols are in the section of the function, so the linker removes them with it.
void @ID@AsmPrinter::emitFunctionBodyStart() {
  for (const std::string &Name : @ID@::symbolsOfUses(*MF))
    OutStreamer->emitLabel(OutContext.createLocalSymbol(Name));
}

void @ID@AsmPrinter::emitInstruction(const MachineInstr *MI) {
  if (MI->getOpcode() == @ID@::WORD)
    return emitWord(*MI);
  const TargetInstrInfo &TII = *MF->getSubtarget().getInstrInfo();
  unsigned Size = 0;
  auto Emit = [&](const MCInst &Inst) {
    EmitToStreamer(*OutStreamer, Inst);
    Size += TII.get(Inst.getOpcode()).getSize();
  };
  MachineBasicBlock::const_instr_iterator I = MI->getIterator();
  MachineBasicBlock::const_instr_iterator E = MI->getParent()->instr_end();
  do {
    if (I->isBundle() || I->isMetaInstruction())
      continue;
    ArrayRef<@ID@::IdiomStep> Idiom = @ID@::idiomOf(I->getOpcode());
    if (Idiom.empty()) {
      // There can be many symbols with the same name.
      if (auto Mark = Marks.find(&*I); Mark != Marks.end())
        OutStreamer->emitLabel(OutContext.createLocalSymbol(Mark->second));
      MCInst Inst;
      lowerMachineInstr(*I, Inst);
      Emit(Inst);
      continue;
    }
    MCOperand Argument;
    if (I->getNumExplicitOperands() > 0)
      lowerOperand(I->getOperand(0), Argument);
    for (const @ID@::IdiomStep &Step : Idiom)
      Emit(@ID@::build(Step, Argument));
  } while (++I != E && I->isInsideBundle());
  for (unsigned Slot = 0; Slot < @ID@::freeDelaySlots(*MI); ++Slot)
    Emit(@ID@::nop());
  // The distances of branches and words depend on this.
  assert(Size == TII.getInstSizeInBytes(*MI) && "LLVM knows another size");
}

char @ID@AsmPrinter::ID = 0;

INITIALIZE_PASS(@ID@AsmPrinter, "@NAME@-asm-printer", "@ID@ Assembly Printer",
                false, false)

extern "C" LLVM_EXTERNAL_VISIBILITY void LLVMInitialize@ID@AsmPrinter() {
  RegisterAsmPrinter<@ID@AsmPrinter> X(get@ID@Target());
}
