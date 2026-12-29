add_llvm_component_library(LLVM@ID@Desc
  AsmBackend.cpp
  AsmInfo.cpp
  CodeEmitter.cpp
  ELFObjectWriter.cpp
  Forms.cpp
  InstPrinter.cpp
  InternalError.cpp
  MCTargetDesc.cpp

  LINK_COMPONENTS
  @ID@Info
  MC
  Support
  TargetParser

  ADD_TO_COMPONENT
  @ID@
  )
