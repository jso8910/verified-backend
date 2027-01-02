include "llvm/Target/Target.td"

class VBRegister<bits<16> Number, string Name> : Register<Name> {
  let Namespace = "@ID@";
  let HWEncoding = Number;
}

@REGISTERS@
// The registers that the allocator may use.
def GPR : RegisterClass<"@ID@", [i32], 32, (add
  @ALLOCATABLE@)>;

// The registers that operands can name, where they are not the same ones. The
// allocator leaves out reserved registers.
@CLASSES@@FLAGS@
def CSR : CalleeSavedRegs<@CALLEE_SAVED@>;
// The registers that a function saves if it changes them.
def Saved : CalleeSavedRegs<@SAVED@>;
def CSR_NoRegs : CalleeSavedRegs<(add)>;

def GPRRegBank : RegisterBank<"GPR", [@REG_BANK_CLASS@]>;

defm : RemapAllTargetPseudoPointerOperands<GPR>;

// The distance from an instruction to a label.
def Label : Operand<OtherVT> {
  let OperandType = "OPERAND_PCREL";
}

class VBInstruction<int Bytes, dag Outs, dag Ins, string Ties = "">
    : Instruction {
  let Namespace = "@ID@";
  let Size = Bytes;
  let OutOperandList = Outs;
  let InOperandList = Ins;
  let Constraints = Ties;
  let hasSideEffects = false;
  let mayLoad = false;
  let mayStore = false;
  // How many instructions after this one run before it takes effect.
  bits<2> DelaySlots = 0;
  let TSFlags{1-0} = DelaySlots;
  bit ReadsPC = false;
  let TSFlags{2} = ReadsPC;
  let hasDelaySlot = !ne(!cast<int>(DelaySlots), 0);
}

class VBPseudo<int Bytes, dag Outs, dag Ins, string Ties = "">
    : VBInstruction<Bytes, Outs, Ins, Ties> {
  let isPseudo = true;
  let isCodeGenOnly = true;
}

let Defs = [@STACK_POINTER@], Uses = [@STACK_POINTER@], hasSideEffects = true in {
  def ADJCALLSTACKDOWN : VBPseudo<0, (outs), (ins i32imm:$amt1, i32imm:$amt2)>;
  def ADJCALLSTACKUP : VBPseudo<0, (outs), (ins i32imm:$amt1, i32imm:$amt2)>;
}

// An address in the stack frame, and accesses to one. The best instructions
// depend on the final offset, so eliminateFrameIndex chooses them. Spilled values
// can have any class. isReMaterializableImpl also asks the rules about the address.
let isReMaterializable = true in
  def P_FRAME_ADDR
    : VBPseudo<0, (outs @REG_BANK_CLASS@:$result), (ins i32imm:$index, i32imm:$offset)>;
let mayLoad = true in
  foreach Access = ["8U", "8S", "16U", "16S", "32"] in
    def P_FRAME_LOAD#Access
        : VBPseudo<0, (outs @REG_BANK_CLASS@:$result), (ins i32imm:$index, i32imm:$offset)>;
let mayStore = true in
  foreach Access = ["8", "16", "32"] in
    def P_FRAME_STORE#Access
        : VBPseudo<0, (outs),
                   (ins @REG_BANK_CLASS@:$value, i32imm:$index, i32imm:$offset)>;

// (select (comparison a b) x y) where no rule fits: the comparison's number, x,
// y, a and b. The last two can be constants.
let usesCustomInserter = true in
  def P_SELECT : VBPseudo<0, (outs GPR:$result),
                          (ins i32imm:$comparison, GPR:$x, GPR:$y,
                               variable_ops)>;

// A word of data between the instructions, with its label.
let isTerminator = true, isBarrier = true, isNotDuplicable = true in
  def WORD : VBPseudo<4, (outs), (ins i32imm:$label, i32imm:$value)>;

@IDIOMS@

// Forms.inc has the encoding and the assembly text.
@INSTRUCTIONS@
include "Rules.td"

def @ID@InstrInfo : InstrInfo;

def : ProcessorModel<"generic", NoSchedModel, []>;
// Only for the trial of the scheduler: no instruction waits for a load, as in our simulator.
def TrialUnitModel : SchedMachineModel {
  let LoadLatency = 1;
  let HighLatency = 1;
  let CompleteModel = 0;
}
def : ProcessorModel<"trial-unit", TrialUnitModel, []>;

def @ID@ : Target {
  let InstructionSet = @ID@InstrInfo;
}
