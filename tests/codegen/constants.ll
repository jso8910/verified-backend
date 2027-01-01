; The test replaces @TYPE@ and @VALUE@.

@variable = external global i32

; A constant that two calls need. LLVM can keep it in a register that the first call does
; not change, or calculate it again.
define void @repeated() {
  call void @take(@TYPE@ @VALUE@)
  call void @take(@TYPE@ @VALUE@)
  ret void
}

; The same with an address in the stack frame.
define void @repeated_address() {
  %object = alloca [4 x i32]
  %place = getelementptr i32, ptr %object, i32 2
  call void @take_address(ptr %place)
  call void @take_address(ptr %place)
  ret void
}

; Nothing else in the loop needs a constant.
define void @in_loop(ptr %to, ptr %condition) {
entry:
  br label %loop
loop:
  store volatile @TYPE@ @VALUE@, ptr %to
  %more = load volatile i1, ptr %condition
  br i1 %more, label %loop, label %exit
exit:
  ret void
}

declare void @take(@TYPE@)
declare void @take_address(ptr)
