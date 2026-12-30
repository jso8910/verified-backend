; Jumps through a register. The instruction may name only some registers, and other
; code uses the same address.
define i32 @jump(ptr %p, i32 %b, i32 %c) {
  indirectbr ptr %p, [label %x, label %y]
x:
  ret i32 %b
y:
  ret i32 %c
}

define i32 @address_is_used_again(ptr %p, i32 %b) {
  %n = ptrtoint ptr %p to i32
  %s = add i32 %n, %b
  indirectbr ptr %p, [label %x, label %y]
x:
  ret i32 %s
y:
  ret i32 %n
}
