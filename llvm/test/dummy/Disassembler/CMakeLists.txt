add_llvm_component_library(LLVM@ID@Disassembler
  Disassembler.cpp

  LINK_COMPONENTS
  @ID@Info
  MC
  MCDisassembler
  Support
  TargetParser

  ADD_TO_COMPONENT
  @ID@
  )
