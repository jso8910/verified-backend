; 64-bit values that nothing uses, but that copies keep until the legalizer.
define i32 @loaded() {
  %half = load volatile i16, ptr null, align 1
  %whole = zext i16 %half to i64
  %compared = icmp sgt i64 %whole, 0
  %result = select i1 %compared, i32 0, i32 0
  ret i32 %result
}

define i32 @calculated() {
  %first = udiv i64 0, 1
  %unused = call i64 @llvm.umin.i64(i64 0, i64 0)
  ret i32 0
}
