add_llvm_component_group(@ID@)

set(LLVM_TARGET_DEFINITIONS Target.td)
tablegen(LLVM @ID@GenInstrInfo.inc -gen-instr-info)
tablegen(LLVM @ID@GenRegisterBank.inc -gen-register-bank)
tablegen(LLVM @ID@GenRegisterInfo.inc -gen-register-info)
tablegen(LLVM @ID@GenSubtargetInfo.inc -gen-subtarget)
add_public_tablegen_target(@ID@CommonTableGen)

# The subdirectories include the files that TableGen writes here.
include_directories(${CMAKE_CURRENT_SOURCE_DIR} ${CMAKE_CURRENT_BINARY_DIR})

add_llvm_target(@ID@CodeGen
  AsmPrinter.cpp
  Branches.cpp
  CallLowering.cpp
  DelaySlotFiller.cpp
  FrameLowering.cpp
  Idioms.cpp
  InstrInfo.cpp
  InstructionSelector.cpp
  LegalizerInfo.cpp
  RegisterBankInfo.cpp
  RegisterInfo.cpp
  Rules.cpp
  Subtarget.cpp
  TargetLowering.cpp
  TargetMachine.cpp
  WordPlacement.cpp

  LINK_COMPONENTS
  @ID@Desc
  @ID@Info
  Analysis
  AsmPrinter
  CodeGen
  CodeGenTypes
  Core
  GlobalISel
  MC
  SelectionDAG
  Support
  Target
  TargetParser

  ADD_TO_COMPONENT
  @ID@
  )

@SUBDIRECTORIES@
