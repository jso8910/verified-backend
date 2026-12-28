add_llvm_component_library(LLVM@ID@AsmParser
  AsmParser.cpp

  LINK_COMPONENTS
  Support

  ADD_TO_COMPONENT
  @ID@
  )
