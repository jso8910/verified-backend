define i32 @shift(i32 %a) {
  %b = mul i32 %a, 8
  ret i32 %b
}

define i32 @sign(ptr %p) {
  %a = load i16, ptr %p
  %b = sext i16 %a to i32
  ret i32 %b
}

; The upper parts of these loads are not used.
define i32 @masked(ptr %p) {
  %a = load i32, ptr %p
  %b = and i32 %a, 255
  ret i32 %b
}

define i32 @signed_part(ptr %p) {
  %a = load i32, ptr %p
  %b = shl i32 %a, 24
  %c = ashr i32 %b, 24
  ret i32 %c
}

define i32 @carry(i32 %a) {
entry:
  br label %loop

loop:
  %i = phi i32 [ %a, %entry ], [ %next, %loop ]
  %sum = call { i32, i1 } @llvm.uadd.with.overflow.i32(i32 %i, i32 5)
  %next = extractvalue { i32, i1 } %sum, 0
  %overflow = extractvalue { i32, i1 } %sum, 1
  br i1 %overflow, label %end, label %loop

end:
  ret i32 %next
}
