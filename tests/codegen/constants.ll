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
define void @in_loop() {
entry:
  br label %loop
loop:
  %more = call zeroext i1 @goes_on(@TYPE@ @VALUE@)
  br i1 %more, label %loop, label %exit
exit:
  ret void
}

declare void @take(@TYPE@)
declare void @take_address(ptr)
declare zeroext i1 @goes_on(@TYPE@)
