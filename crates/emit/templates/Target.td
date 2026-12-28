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
defm : RemapAllTargetPseudoPointerOperands<GPR>;

// The distance from an instruction to a label.
def Label : Operand<OtherVT> {
  let OperandType = "OPERAND_PCREL";
}

// Forms.inc has the encoding and the assembly text.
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
}

@INSTRUCTIONS@
def @ID@InstrInfo : InstrInfo;

def : ProcessorModel<"generic", NoSchedModel, []>;

def @ID@ : Target {
  let InstructionSet = @ID@InstrInfo;
}
