; Each pair of functions calculates the same in a loop. The first one calculates
; `%x` again in each round, and the second one only once before the loop. LLVM
; must make the first one like the second one.

define void @add_inside(ptr %p, i32 %a, i32 %b, i32 %n) {
entry:
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %next, %loop ]
  %x = add i32 %a, %b
  store volatile i32 %x, ptr %p
  %next = add i32 %i, 1
  %more = icmp ne i32 %next, %n
  br i1 %more, label %loop, label %exit
exit:
  ret void
}

define void @add_outside(ptr %p, i32 %a, i32 %b, i32 %n) {
entry:
  %x = add i32 %a, %b
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %next, %loop ]
  store volatile i32 %x, ptr %p
  %next = add i32 %i, 1
  %more = icmp ne i32 %next, %n
  br i1 %more, label %loop, label %exit
exit:
  ret void
}

; A comparison whose result is a number. Its rule can pass a flag, or it becomes
; a branch, which must stay.
define i32 @compare(i32 %a, i32 %b, i32 %c, i32 %n) {
entry:
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %next, %loop ]
  %sum = phi i32 [ 0, %entry ], [ %new, %loop ]
  %less = icmp ult i32 %a, %b
  %x = select i1 %less, i32 %c, i32 %i
  %new = add i32 %sum, %x
  %next = add i32 %i, 1
  %more = icmp ne i32 %next, %n
  br i1 %more, label %loop, label %exit
exit:
  ret i32 %new
}
