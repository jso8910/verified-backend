add_llvm_component_group(@ID@)

set(LLVM_TARGET_DEFINITIONS Target.td)
tablegen(LLVM @ID@GenRegisterInfo.inc -gen-register-info)
tablegen(LLVM @ID@GenSubtargetInfo.inc -gen-subtarget)
add_public_tablegen_target(@ID@CommonTableGen)

add_llvm_component_library(LLVM@ID@Info
  TargetInfo.cpp

  PARTIAL_SOURCES_INTENDED

  LINK_COMPONENTS
  MC
  Support
  TargetParser

  ADD_TO_COMPONENT
  @ID@
  )

add_llvm_target(@ID@CodeGen
  TargetMachine.cpp

  PARTIAL_SOURCES_INTENDED

  LINK_COMPONENTS
  @ID@Info
  Analysis
  Core
  Support
  Target
  TargetParser

  ADD_TO_COMPONENT
  @ID@
  )

add_subdirectory(Disassembler)
