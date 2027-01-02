add_llvm_component_group(@ID@)

set(LLVM_TARGET_DEFINITIONS Target.td)
tablegen(LLVM @ID@GenInstrInfo.inc -gen-instr-info)
tablegen(LLVM @ID@GenRegisterBank.inc -gen-register-bank)
tablegen(LLVM @ID@GenRegisterInfo.inc -gen-register-info)
tablegen(LLVM @ID@GenSubtargetInfo.inc -gen-subtarget)
set(LLVM_TARGET_DEFINITIONS Combiner.td)
foreach(stage PreLegalizer PostLegalizer)
  tablegen(LLVM @ID@Gen${stage}Combiner.inc -gen-global-isel-combiner
    -combiners=@ID@${stage}Combiner)
endforeach()
add_public_tablegen_target(@ID@CommonTableGen)

# The subdirectories include the files that TableGen writes here.
include_directories(${CMAKE_CURRENT_SOURCE_DIR} ${CMAKE_CURRENT_BINARY_DIR})

add_llvm_target(@ID@CodeGen
  AsmPrinter.cpp
  Branches.cpp
  CallLowering.cpp
  Combines.cpp
  DelaySlotFiller.cpp
  FrameLowering.cpp
  Idioms.cpp
  InstrInfo.cpp
  InstructionSelector.cpp
  LegalizerInfo.cpp
  Marks.cpp
  Operations.cpp
  PostLegalizerCombiner.cpp
  PreLegalizerCombiner.cpp
  RegisterBankInfo.cpp
  RegisterInfo.cpp
  Roots.cpp
  Rules.cpp
  StepCosts.cpp
  Subtarget.cpp
  TargetLowering.cpp
  TargetMachine.cpp
  Unsupported.cpp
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
  TransformUtils

  ADD_TO_COMPONENT
  @ID@
  )

@SUBDIRECTORIES@
