add_llvm_component_library(LLVM@ID@Desc
  MCTargetDesc.cpp

  LINK_COMPONENTS
  Support

  ADD_TO_COMPONENT
  @ID@
  )
