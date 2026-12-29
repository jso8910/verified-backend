; Each loop checks %b before it calculates. LLVM must not calculate before the
; check, since a manual may not define the instruction there. Two equal
; operations tempt MachineCSE to move one before both checks, and then
; MachineLICM moves it out of the loop.

define i32 @divide(i32 %a, i32 %b, i32 %n) {
entry:
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %next, %latch ]
  %start = phi i32 [ 0, %entry ], [ %end, %latch ]
  %skip.first = icmp eq i32 %b, 0
  br i1 %skip.first, label %middle, label %first
first:
  %x = udiv i32 %a, %b
  %sum = add i32 %start, %x
  br label %middle
middle:
  %half = phi i32 [ %start, %loop ], [ %sum, %first ]
  %skip.second = icmp ult i32 %b, 5
  br i1 %skip.second, label %latch, label %second
second:
  %y = udiv i32 %a, %b
  %changed = xor i32 %half, %y
  br label %latch
latch:
  %end = phi i32 [ %half, %middle ], [ %changed, %second ]
  %next = add i32 %i, 1
  %done = icmp uge i32 %next, %n
  br i1 %done, label %exit, label %loop
exit:
  ret i32 %end
}

define i32 @shift_left(i32 %a, i32 %b, i32 %n) {
entry:
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %next, %latch ]
  %start = phi i32 [ 0, %entry ], [ %end, %latch ]
  %skip.first = icmp ugt i32 %b, 31
  br i1 %skip.first, label %middle, label %first
first:
  %x = shl i32 %a, %b
  %sum = add i32 %start, %x
  br label %middle
middle:
  %half = phi i32 [ %start, %loop ], [ %sum, %first ]
  %skip.second = icmp ugt i32 %b, 20
  br i1 %skip.second, label %latch, label %second
second:
  %y = shl i32 %a, %b
  %changed = xor i32 %half, %y
  br label %latch
latch:
  %end = phi i32 [ %half, %middle ], [ %changed, %second ]
  %next = add i32 %i, 1
  %done = icmp uge i32 %next, %n
  br i1 %done, label %exit, label %loop
exit:
  ret i32 %end
}

define i32 @shift_right(i32 %a, i32 %b, i32 %n) {
entry:
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %next, %latch ]
  %start = phi i32 [ 0, %entry ], [ %end, %latch ]
  %skip.first = icmp ugt i32 %b, 31
  br i1 %skip.first, label %middle, label %first
first:
  %x = lshr i32 %a, %b
  %sum = add i32 %start, %x
  br label %middle
middle:
  %half = phi i32 [ %start, %loop ], [ %sum, %first ]
  %skip.second = icmp ugt i32 %b, 20
  br i1 %skip.second, label %latch, label %second
second:
  %y = lshr i32 %a, %b
  %changed = xor i32 %half, %y
  br label %latch
latch:
  %end = phi i32 [ %half, %middle ], [ %changed, %second ]
  %next = add i32 %i, 1
  %done = icmp uge i32 %next, %n
  br i1 %done, label %exit, label %loop
exit:
  ret i32 %end
}
