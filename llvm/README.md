# The fixed LLVM patch

LLVM, Clang and LLD have closed lists of targets. `fixed.patch` opens them once, for every ISA: it adds 16 placeholder architectures and reads the rest from a directory of generated files. It applies to LLVM 23.1.7 and has LLVM's license, Apache-2.0 with LLVM exceptions.

```sh
scripts/fetch-llvm.sh                                        # download LLVM to $VB_ROOT
scripts/build-llvm.sh --targets DIR NAME clang lld llvm-mc   # do that if needed, apply the patch and build
scripts/check-llvm-patch.sh NAME                             # test the patch
```

## Generated files

`DIR` has one subdirectory for each target, up to 16. Its name is the target's identifier, `Id`: "VB", then letters and digits.

```
DIR/VBToyMin/
  Target.inc              name, ELF machine number, data layout, relocations
  CMakeLists.txt          the LLVM target, as in llvm/lib/Target/*
  Clang/TargetInfo.cpp    types and macros for Clang
  Clang/ABIInfo.cpp       how Clang passes arguments
  LLD/Target.cpp          how LLD applies relocations
```

All five are required. [test/dummy](test/dummy) is a complete, small example, with `@ID@` and similar marks in place of the values.

**`Target.inc`** has one `VB_TARGET` line, and a `VB_RELOC` line for each relocation type:

```c
VB_TARGET(VBToyMin, "vbtoymin", 0x7660, "e-m:e-p:32:32-i64:64-n32-S64", true)
VB_RELOC(VBToyMin, R_TOYMIN_NONE, 0)
VB_RELOC(VBToyMin, R_TOYMIN_32, 1)
```

| Field | Rule |
|---|---|
| Name | The triple's architecture, as in `--target=vbtoymin-unknown-elf`. "vb", a lower-case letter, then lower-case letters and digits. |
| Machine number | 1 to 0xffff. See below. |
| Data layout | Starts with `e-` or `E-`, which also decides the byte order. Has 32-bit pointers, written out as `-p:32:`. |
| Signed `char` | `true` or `false`, from the ABI: whether plain `char` is signed in C. |

Names and machine numbers must differ between targets. CMake or the compiler rejects a file that breaks these rules. Generated C++ takes the values from `llvm/TargetParser/VBTargetConstants.h` and does not repeat them: `llvm::VB::VBToyMin::Arch`, `::EMachine` and `::R_TOYMIN_32`.

**`CMakeLists.txt`** and the files it names follow LLVM's conventions for a target called `Id`. The libraries are `LLVM<Id>Info`, `LLVM<Id>Desc`, `LLVM<Id>CodeGen`, `LLVM<Id>AsmParser` and `LLVM<Id>Disassembler`. LLVM calls these functions, so they must exist:

| Function | When |
|---|---|
| `LLVMInitialize<Id>TargetInfo`, `…TargetMC`, `…Target` | always |
| `LLVMInitialize<Id>AsmPrinter` | a file here is named `*AsmPrinter.cpp` |
| `LLVMInitialize<Id>AsmParser` | `AsmParser/CMakeLists.txt` exists |
| `LLVMInitialize<Id>Disassembler` | `Disassembler/CMakeLists.txt` exists |

**The other files** each define one function. They are compiled as part of `clangBasic`, `clangCodeGen` and `lldELF`, so they can include those libraries' private headers.

| File | Function |
|---|---|
| `Clang/TargetInfo.cpp` | `std::unique_ptr<TargetInfo> clang::targets::create<Id>TargetInfo(const llvm::Triple &, const TargetOptions &)` |
| `Clang/ABIInfo.cpp` | `std::unique_ptr<TargetCodeGenInfo> clang::CodeGen::create<Id>TargetCodeGenInfo(CodeGenModule &)` |
| `LLD/Target.cpp` | `void lld::elf::set<Id>TargetInfo(Ctx &)`, which sets `ctx.target` |

The `clang::TargetInfo` constructor should call `resetDataLayout()`, which reads the layout from `Target.inc`.

Write a file only when its contents change, because Ninja goes by file times. Delete files that are no longer generated, because CMake looks for the optional ones.

## Machine numbers

Use 0x7660 to 0x766f by default, one for each target. No machine in the ELF registry or in GNU binutils has these numbers, so such objects cannot be confused with real ones.

Use the real number, such as 92 for OpenRISC, only when other tools must read the files. The objects must then follow the real ABI, including `e_flags`: the generated object writer sets them in objects, and `calcEFlags` in `LLD/Target.cpp` sets them in linked files. A real number that LLVM also knows has these effects, only in builds with that target:

- **LLVM tools** treat 32-bit files with that number and byte order as the generated target's, and ignore attributes in them that name features of LLVM's own target. Relocation types missing from `Target.inc` keep LLVM's names.
- **LLD** uses its own code where it has any, for example for RISC-V (243) and ARM (40). `LLD/Target.cpp` is then unused. Many parts of LLD test for these numbers, and mixing them with generated code would be fragile. LLD has no code for OpenRISC (92) or Lanai (244), so it uses the generated file.

## What the patch fixes for every target

- 32-bit pointers and ELF.
- Library calls: LLVM's defaults for a 32-bit CPU. These include the compiler-rt integer and soft-float functions, `memcpy` and its relatives, atomics and libm. The list says what LLVM may call, not what a runtime library provides.
- Clang's bare-metal driver: static code, no host headers, `ld.lld` and compiler-rt.

The patch also corrects two of LLVM's combining rules, `load_and_mask` and `sext_inreg_of_load`. They replace a load of which only the low part is used by a smaller load from the same address. On a big-endian machine, that reads the upper part. LLVM's main branch still did this on 2026-12-28.

Not supported: link-time optimization, thread-local storage in LLD, and choosing the target by `ld.lld -m` or `OUTPUT_FORMAT`. LLD takes the target from the first object file.

## How it works

`Triple.h` gets `vb0` to `vb15` and nothing generated. CMake lists the `Target.inc` files in `llvm/Config/VBTargets.def` in the build directory. Only four files of LLVM read that list: `TargetParser/VBTargets.cpp`, which answers all of LLVM's questions about a target, and one file named `VB.cpp` in each of `clangBasic`, `clangCodeGen` and `lldELF`, which calls the generated functions. Placeholders are assigned in alphabetical order, so their numbers mean nothing outside one build.

## Changing the patch

Edit the source in `$VB_ROOT`, then:

```sh
scripts/patch-llvm.sh --save       # write the source's changes to llvm/fixed.patch
scripts/check-llvm-patch.sh NAME
```

All worktrees share that source. `patch-llvm.sh` stops if it contains anything except the current patch, and says how to discard it.

To move to a new LLVM version: check out the new tag in `$VB_ROOT`, change [`revision`](revision), run `git apply --3way` with the patch, resolve conflicts, and save. Then look for compiler warnings about `vb0` in a `switch`: they mark new places that list every architecture. Search also for `Triple::lanai` and `Triple::xtensa`, because a `switch` with a default gives no warning.
