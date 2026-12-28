add_llvm_component_group(@ID@)

set(LLVM_TARGET_DEFINITIONS Target.td)
tablegen(LLVM @ID@GenInstrInfo.inc -gen-instr-info)
tablegen(LLVM @ID@GenRegisterInfo.inc -gen-register-info)
tablegen(LLVM @ID@GenSubtargetInfo.inc -gen-subtarget)
add_public_tablegen_target(@ID@CommonTableGen)

# The subdirectories include the files that TableGen writes here.
include_directories(${CMAKE_CURRENT_SOURCE_DIR} ${CMAKE_CURRENT_BINARY_DIR})

add_llvm_target(@ID@CodeGen
  TargetMachine.cpp

  LINK_COMPONENTS
  @ID@Desc
  @ID@Info
  Analysis
  Core
  Support
  Target
  TargetParser

  ADD_TO_COMPONENT
  @ID@
  )

@SUBDIRECTORIES@
