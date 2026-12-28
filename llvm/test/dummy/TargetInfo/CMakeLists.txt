add_llvm_component_library(LLVM@ID@Info
  TargetInfo.cpp

  LINK_COMPONENTS
  MC
  Support
  TargetParser

  ADD_TO_COMPONENT
  @ID@
  )
