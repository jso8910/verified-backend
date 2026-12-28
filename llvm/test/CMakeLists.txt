# Runs only the part of LLVM's configuration that finds generated targets.
# Arguments: VB_ROOT and LLVM_VB_TARGETS_DIR.
cmake_minimum_required(VERSION 3.20)
project(FindGeneratedTargets NONE)
include(${VB_ROOT}/llvm/cmake/modules/VBTargets.cmake)
configure_file(${VB_ROOT}/llvm/include/llvm/Config/VBTargets.def.in
  include/llvm/Config/VBTargets.def)
