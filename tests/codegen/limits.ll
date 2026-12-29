; Operations on undefined values whose result has a limit, whatever the values
; are, such as `umax(undef, a) >= a`. Each function returns 1 if it is kept.
; This is an extra check beside `undefined.ll`: it also passes if a rewrite
; calculates a value twice, and if indexes of vectors are not frozen. Without the
; replacement of undefined values by 0, LLVM's own check refuses `usub_sat_32`
; for RV32IM.

define i32 @umax_8(i32 %a, i32 %b, i32 %t) {
  %z = trunc i32 %a to i8
  %m = call i8 @llvm.umax.i8(i8 undef, i8 %z)
  %c = icmp uge i8 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @umin_8(i32 %a, i32 %b, i32 %t) {
  %z = trunc i32 %a to i8
  %m = call i8 @llvm.umin.i8(i8 undef, i8 %z)
  %c = icmp ule i8 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @smax_8(i32 %a, i32 %b, i32 %t) {
  %z = trunc i32 %a to i8
  %m = call i8 @llvm.smax.i8(i8 undef, i8 %z)
  %c = icmp sge i8 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @smin_8(i32 %a, i32 %b, i32 %t) {
  %z = trunc i32 %a to i8
  %m = call i8 @llvm.smin.i8(i8 undef, i8 %z)
  %c = icmp sle i8 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @uadd_sat_8(i32 %a, i32 %b, i32 %t) {
  %z = trunc i32 %a to i8
  %m = call i8 @llvm.uadd.sat.i8(i8 undef, i8 %z)
  %c = icmp uge i8 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @usub_sat_8(i32 %a, i32 %b, i32 %t) {
  %z = trunc i32 %a to i8
  %m = call i8 @llvm.usub.sat.i8(i8 %z, i8 undef)
  %c = icmp ule i8 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @ctlz_8(i32 %a, i32 %b, i32 %t) {
  %m = call i8 @llvm.ctlz.i8(i8 undef, i1 false)
  %c = icmp ule i8 %m, 8
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @cttz_8(i32 %a, i32 %b, i32 %t) {
  %m = call i8 @llvm.cttz.i8(i8 undef, i1 false)
  %c = icmp ule i8 %m, 8
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @ctpop_8(i32 %a, i32 %b, i32 %t) {
  %m = call i8 @llvm.ctpop.i8(i8 undef)
  %c = icmp ule i8 %m, 8
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @abs_8(i32 %a, i32 %b, i32 %t) {
  %m = call i8 @llvm.abs.i8(i8 undef, i1 false)
  %c = icmp ule i8 %m, -128
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @urem_8(i32 %a, i32 %b, i32 %t) {
  %m = urem i8 undef, 10
  %c = icmp ult i8 %m, 10
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @udiv_8(i32 %a, i32 %b, i32 %t) {
  %m = udiv i8 undef, 3
  %c = icmp ule i8 %m, 85
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @lshr_8(i32 %a, i32 %b, i32 %t) {
  %m = lshr i8 undef, 4
  %c = icmp ule i8 %m, 15
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @srem_8(i32 %a, i32 %b, i32 %t) {
  %n = srem i8 undef, 10
  %m = add i8 %n, 9
  %c = icmp ule i8 %m, 18
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @mul_8(i32 %a, i32 %b, i32 %t) {
  %n = mul i8 undef, 2
  %m = and i8 %n, 1
  %c = icmp eq i8 %m, 0
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @shl_8(i32 %a, i32 %b, i32 %t) {
  %n = shl i8 undef, 4
  %m = and i8 %n, 15
  %c = icmp eq i8 %m, 0
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @and_8(i32 %a, i32 %b, i32 %t) {
  %n = and i8 undef, 12
  %m = and i8 %n, 3
  %c = icmp eq i8 %m, 0
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @or_8(i32 %a, i32 %b, i32 %t) {
  %n = or i8 undef, 1
  %m = and i8 %n, 1
  %c = icmp eq i8 %m, 1
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @zext_8(i32 %a, i32 %b, i32 %t) {
  %n = zext i8 undef to i64
  %c = icmp ult i64 %n, 256
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @sext_8(i32 %a, i32 %b, i32 %t) {
  %n = sext i8 undef to i64
  %m = add i64 %n, 128
  %c = icmp ult i64 %m, 256
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @umax_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.umax.i32(i32 undef, i32 %a)
  %c = icmp uge i32 %m, %a
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @umin_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.umin.i32(i32 undef, i32 %a)
  %c = icmp ule i32 %m, %a
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @smax_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.smax.i32(i32 undef, i32 %a)
  %c = icmp sge i32 %m, %a
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @smin_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.smin.i32(i32 undef, i32 %a)
  %c = icmp sle i32 %m, %a
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @uadd_sat_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.uadd.sat.i32(i32 undef, i32 %a)
  %c = icmp uge i32 %m, %a
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @usub_sat_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.usub.sat.i32(i32 %a, i32 undef)
  %c = icmp ule i32 %m, %a
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @ctlz_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.ctlz.i32(i32 undef, i1 false)
  %c = icmp ule i32 %m, 32
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @cttz_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.cttz.i32(i32 undef, i1 false)
  %c = icmp ule i32 %m, 32
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @ctpop_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.ctpop.i32(i32 undef)
  %c = icmp ule i32 %m, 32
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @abs_32(i32 %a, i32 %b, i32 %t) {
  %m = call i32 @llvm.abs.i32(i32 undef, i1 false)
  %c = icmp ule i32 %m, -2147483648
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @urem_32(i32 %a, i32 %b, i32 %t) {
  %m = urem i32 undef, 10
  %c = icmp ult i32 %m, 10
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @udiv_32(i32 %a, i32 %b, i32 %t) {
  %m = udiv i32 undef, 3
  %c = icmp ule i32 %m, 1431655765
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @lshr_32(i32 %a, i32 %b, i32 %t) {
  %m = lshr i32 undef, 4
  %c = icmp ule i32 %m, 268435455
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @srem_32(i32 %a, i32 %b, i32 %t) {
  %n = srem i32 undef, 10
  %m = add i32 %n, 9
  %c = icmp ule i32 %m, 18
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @mul_32(i32 %a, i32 %b, i32 %t) {
  %n = mul i32 undef, 2
  %m = and i32 %n, 1
  %c = icmp eq i32 %m, 0
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @shl_32(i32 %a, i32 %b, i32 %t) {
  %n = shl i32 undef, 4
  %m = and i32 %n, 15
  %c = icmp eq i32 %m, 0
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @and_32(i32 %a, i32 %b, i32 %t) {
  %n = and i32 undef, 12
  %m = and i32 %n, 3
  %c = icmp eq i32 %m, 0
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @or_32(i32 %a, i32 %b, i32 %t) {
  %n = or i32 undef, 1
  %m = and i32 %n, 1
  %c = icmp eq i32 %m, 1
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @zext_32(i32 %a, i32 %b, i32 %t) {
  %n = zext i32 undef to i64
  %c = icmp ult i64 %n, 4294967296
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @sext_32(i32 %a, i32 %b, i32 %t) {
  %n = sext i32 undef to i64
  %m = add i64 %n, 2147483648
  %c = icmp ult i64 %m, 4294967296
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @umax_64(i32 %a, i32 %b, i32 %t) {
  %z = zext i32 %a to i64
  %m = call i64 @llvm.umax.i64(i64 undef, i64 %z)
  %c = icmp uge i64 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @umin_64(i32 %a, i32 %b, i32 %t) {
  %z = zext i32 %a to i64
  %m = call i64 @llvm.umin.i64(i64 undef, i64 %z)
  %c = icmp ule i64 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @smax_64(i32 %a, i32 %b, i32 %t) {
  %z = zext i32 %a to i64
  %m = call i64 @llvm.smax.i64(i64 undef, i64 %z)
  %c = icmp sge i64 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @smin_64(i32 %a, i32 %b, i32 %t) {
  %z = zext i32 %a to i64
  %m = call i64 @llvm.smin.i64(i64 undef, i64 %z)
  %c = icmp sle i64 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @uadd_sat_64(i32 %a, i32 %b, i32 %t) {
  %z = zext i32 %a to i64
  %m = call i64 @llvm.uadd.sat.i64(i64 undef, i64 %z)
  %c = icmp uge i64 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @usub_sat_64(i32 %a, i32 %b, i32 %t) {
  %z = zext i32 %a to i64
  %m = call i64 @llvm.usub.sat.i64(i64 %z, i64 undef)
  %c = icmp ule i64 %m, %z
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @ctlz_64(i32 %a, i32 %b, i32 %t) {
  %m = call i64 @llvm.ctlz.i64(i64 undef, i1 false)
  %c = icmp ule i64 %m, 64
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @cttz_64(i32 %a, i32 %b, i32 %t) {
  %m = call i64 @llvm.cttz.i64(i64 undef, i1 false)
  %c = icmp ule i64 %m, 64
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @ctpop_64(i32 %a, i32 %b, i32 %t) {
  %m = call i64 @llvm.ctpop.i64(i64 undef)
  %c = icmp ule i64 %m, 64
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @abs_64(i32 %a, i32 %b, i32 %t) {
  %m = call i64 @llvm.abs.i64(i64 undef, i1 false)
  %c = icmp ule i64 %m, -9223372036854775808
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @urem_64(i32 %a, i32 %b, i32 %t) {
  %m = urem i64 undef, 10
  %c = icmp ult i64 %m, 10
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @udiv_64(i32 %a, i32 %b, i32 %t) {
  %m = udiv i64 undef, 3
  %c = icmp ule i64 %m, 6148914691236517205
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @lshr_64(i32 %a, i32 %b, i32 %t) {
  %m = lshr i64 undef, 4
  %c = icmp ule i64 %m, 1152921504606846975
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @srem_64(i32 %a, i32 %b, i32 %t) {
  %n = srem i64 undef, 10
  %m = add i64 %n, 9
  %c = icmp ule i64 %m, 18
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @mul_64(i32 %a, i32 %b, i32 %t) {
  %n = mul i64 undef, 2
  %m = and i64 %n, 1
  %c = icmp eq i64 %m, 0
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @shl_64(i32 %a, i32 %b, i32 %t) {
  %n = shl i64 undef, 4
  %m = and i64 %n, 15
  %c = icmp eq i64 %m, 0
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @and_64(i32 %a, i32 %b, i32 %t) {
  %n = and i64 undef, 12
  %m = and i64 %n, 3
  %c = icmp eq i64 %m, 0
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @or_64(i32 %a, i32 %b, i32 %t) {
  %n = or i64 undef, 1
  %m = and i64 %n, 1
  %c = icmp eq i64 %m, 1
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @sext_1(i32 %a, i32 %b, i32 %t) {
  %n = sext i1 undef to i32
  %m = add i32 %n, 1
  %c = icmp ule i32 %m, 1
  %r = zext i1 %c to i32
  ret i32 %r
}

define i32 @zext_1(i32 %a, i32 %b, i32 %t) {
  %n = zext i1 undef to i32
  %c = icmp ule i32 %n, 1
  %r = zext i1 %c to i32
  ret i32 %r
}

declare i32 @llvm.abs.i32(i32, i1)
declare i32 @llvm.ctlz.i32(i32, i1)
declare i32 @llvm.ctpop.i32(i32)
declare i32 @llvm.cttz.i32(i32, i1)
declare i32 @llvm.smax.i32(i32, i32)
declare i32 @llvm.smin.i32(i32, i32)
declare i32 @llvm.uadd.sat.i32(i32, i32)
declare i32 @llvm.umax.i32(i32, i32)
declare i32 @llvm.umin.i32(i32, i32)
declare i32 @llvm.usub.sat.i32(i32, i32)
declare i64 @llvm.abs.i64(i64, i1)
declare i64 @llvm.ctlz.i64(i64, i1)
declare i64 @llvm.ctpop.i64(i64)
declare i64 @llvm.cttz.i64(i64, i1)
declare i64 @llvm.smax.i64(i64, i64)
declare i64 @llvm.smin.i64(i64, i64)
declare i64 @llvm.uadd.sat.i64(i64, i64)
declare i64 @llvm.umax.i64(i64, i64)
declare i64 @llvm.umin.i64(i64, i64)
declare i64 @llvm.usub.sat.i64(i64, i64)
declare i8 @llvm.abs.i8(i8, i1)
declare i8 @llvm.ctlz.i8(i8, i1)
declare i8 @llvm.ctpop.i8(i8)
declare i8 @llvm.cttz.i8(i8, i1)
declare i8 @llvm.smax.i8(i8, i8)
declare i8 @llvm.smin.i8(i8, i8)
declare i8 @llvm.uadd.sat.i8(i8, i8)
declare i8 @llvm.umax.i8(i8, i8)
declare i8 @llvm.umin.i8(i8, i8)
declare i8 @llvm.usub.sat.i8(i8, i8)
