; The last two arguments of the call are copied to their registers after the first one. The
; constant is calculated in between. It must not overwrite the first argument.
define i32 @call_with_constant(i32 %a, i32 %b, i32 %c) {
  %r = call i32 @join(i32 %b, i32 77, i32 %c)
  ret i32 %r
}

define i32 @join(i32 %a, i32 %b, i32 %c) noinline optnone {
  %x = sub i32 %a, %b
  %y = xor i32 %x, %c
  ret i32 %y
}
