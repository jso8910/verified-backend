; Functions that use undefined values, and still have a defined result, which
; `check_undefined` in select.rs calculates. A frozen value is the same at each
; use. The rule `select_masked` reads its last operand twice, also if the select
; does not choose it.

define i32 @pass(i32 %a, i32 %b) noinline {
  %sum = add i32 %a, %b
  ret i32 %sum
}

define i32 @first(i32 %a, i32 %b) noinline {
  ret i32 %a
}

define i32 @frozen(i32 %a, i32 %b, i32 %t) {
  %x = freeze i32 undef
  %product = mul i32 %a, %b
  %one = xor i32 %product, %x
  %two = xor i32 %one, %x
  ret i32 %two
}

define i32 @frozen_poison(i32 %a, i32 %b, i32 %t) {
  %x = freeze i32 poison
  %product = mul i32 %a, %b
  %one = xor i32 %product, %x
  %two = xor i32 %one, %x
  ret i32 %two
}

define i32 @frozen_i1(i32 %a, i32 %b, i32 %t) {
  %x = freeze i1 undef
  %product = mul i32 %a, %b
  %x.first = zext i1 %x to i32
  %x.second = zext i1 %x to i32
  %one = xor i32 %product, %x.first
  %two = xor i32 %one, %x.second
  ret i32 %two
}

define i32 @frozen_i8(i32 %a, i32 %b, i32 %t) {
  %x = freeze i8 undef
  %product = mul i32 %a, %b
  %x.first = zext i8 %x to i32
  %x.second = zext i8 %x to i32
  %one = xor i32 %product, %x.first
  %two = xor i32 %one, %x.second
  ret i32 %two
}

define i32 @frozen_i16(i32 %a, i32 %b, i32 %t) {
  %x = freeze i16 undef
  %product = mul i32 %a, %b
  %x.first = zext i16 %x to i32
  %x.second = zext i16 %x to i32
  %one = xor i32 %product, %x.first
  %two = xor i32 %one, %x.second
  ret i32 %two
}

define i32 @frozen_i64(i32 %a, i32 %b, i32 %t) {
  %x = freeze i64 undef
  %product = mul i32 %a, %b
  %high = lshr i64 %x, 32
  %mixed = xor i64 %x, %high
  %x.first = trunc i64 %mixed to i32
  %high.again = lshr i64 %x, 32
  %mixed.again = xor i64 %high.again, %x
  %x.second = trunc i64 %mixed.again to i32
  %one = xor i32 %product, %x.first
  %two = xor i32 %one, %x.second
  ret i32 %two
}

define i32 @frozen_pointer(i32 %a, i32 %b, i32 %t) {
  %x = freeze ptr undef
  %product = mul i32 %a, %b
  %x.first = ptrtoint ptr %x to i32
  %x.second = ptrtoint ptr %x to i32
  %one = xor i32 %product, %x.first
  %two = xor i32 %one, %x.second
  ret i32 %two
}

define i32 @frozen_shift(i32 %a, i32 %b, i32 %t) {
  %shifted = shl i32 %a, 40
  %x = freeze i32 %shifted
  %product = mul i32 %a, %b
  %one = xor i32 %product, %x
  %two = xor i32 %one, %x
  ret i32 %two
}

; Here, an instruction calculates %shifted when the program runs, so no value is
; undefined in the machine code. This test also passes without the replacement
; of undefined values by 0. It shows that a copy is enough for `freeze` of poison.
define i32 @frozen_shift_by_operand(i32 %a, i32 %b, i32 %t) {
  %shifted = shl i32 %a, %t
  %x = freeze i32 %shifted
  %product = mul i32 %a, %b
  %one = xor i32 %product, %x
  %two = xor i32 %one, %x
  ret i32 %two
}

define i32 @frozen_phi(i32 %a, i32 %b, i32 %t) {
  %negative = icmp slt i32 %t, 0
  br i1 %negative, label %left, label %right
left:
  br label %join
right:
  br label %join
join:
  %either = phi i32 [ undef, %left ], [ poison, %right ]
  %x = freeze i32 %either
  %product = mul i32 %a, %b
  %one = xor i32 %product, %x
  %two = xor i32 %one, %x
  ret i32 %two
}

define i32 @frozen_loop(i32 %a, i32 %b, i32 %t) {
  %x = freeze i32 undef
  br label %loop
loop:
  %i = phi i32 [ 0, %0 ], [ %next, %loop ]
  %sum = phi i32 [ %a, %0 ], [ %two, %loop ]
  %one = add i32 %sum, %x
  %next = add i32 %i, 1
  %most = sub i32 %one, %x
  %two = add i32 %most, %b
  %done = icmp eq i32 %next, 5
  br i1 %done, label %exit, label %loop
exit:
  ret i32 %two
}

define i32 @frozen_spilled(i32 %a, i32 %b, i32 %t) {
  %x0 = freeze i32 undef
  %p0 = call i32 @pass(i32 %x0, i32 %b)
  %x1 = freeze i32 undef
  %p1 = call i32 @pass(i32 %x1, i32 %b)
  %x2 = freeze i32 undef
  %p2 = call i32 @pass(i32 %x2, i32 %b)
  %x3 = freeze i32 undef
  %p3 = call i32 @pass(i32 %x3, i32 %b)
  %x4 = freeze i32 undef
  %p4 = call i32 @pass(i32 %x4, i32 %b)
  %x5 = freeze i32 undef
  %p5 = call i32 @pass(i32 %x5, i32 %b)
  %x6 = freeze i32 undef
  %p6 = call i32 @pass(i32 %x6, i32 %b)
  %x7 = freeze i32 undef
  %p7 = call i32 @pass(i32 %x7, i32 %b)
  %x8 = freeze i32 undef
  %p8 = call i32 @pass(i32 %x8, i32 %b)
  %x9 = freeze i32 undef
  %p9 = call i32 @pass(i32 %x9, i32 %b)
  %x10 = freeze i32 undef
  %p10 = call i32 @pass(i32 %x10, i32 %b)
  %x11 = freeze i32 undef
  %p11 = call i32 @pass(i32 %x11, i32 %b)
  %x12 = freeze i32 undef
  %p12 = call i32 @pass(i32 %x12, i32 %b)
  %x13 = freeze i32 undef
  %p13 = call i32 @pass(i32 %x13, i32 %b)
  %x14 = freeze i32 undef
  %p14 = call i32 @pass(i32 %x14, i32 %b)
  %x15 = freeze i32 undef
  %p15 = call i32 @pass(i32 %x15, i32 %b)
  %x16 = freeze i32 undef
  %p16 = call i32 @pass(i32 %x16, i32 %b)
  %x17 = freeze i32 undef
  %p17 = call i32 @pass(i32 %x17, i32 %b)
  %x18 = freeze i32 undef
  %p18 = call i32 @pass(i32 %x18, i32 %b)
  %x19 = freeze i32 undef
  %p19 = call i32 @pass(i32 %x19, i32 %b)
  %x20 = freeze i32 undef
  %p20 = call i32 @pass(i32 %x20, i32 %b)
  %x21 = freeze i32 undef
  %p21 = call i32 @pass(i32 %x21, i32 %b)
  %x22 = freeze i32 undef
  %p22 = call i32 @pass(i32 %x22, i32 %b)
  %x23 = freeze i32 undef
  %p23 = call i32 @pass(i32 %x23, i32 %b)
  %x24 = freeze i32 undef
  %p24 = call i32 @pass(i32 %x24, i32 %b)
  %x25 = freeze i32 undef
  %p25 = call i32 @pass(i32 %x25, i32 %b)
  %x26 = freeze i32 undef
  %p26 = call i32 @pass(i32 %x26, i32 %b)
  %x27 = freeze i32 undef
  %p27 = call i32 @pass(i32 %x27, i32 %b)
  %x28 = freeze i32 undef
  %p28 = call i32 @pass(i32 %x28, i32 %b)
  %x29 = freeze i32 undef
  %p29 = call i32 @pass(i32 %x29, i32 %b)
  %x30 = freeze i32 undef
  %p30 = call i32 @pass(i32 %x30, i32 %b)
  %x31 = freeze i32 undef
  %p31 = call i32 @pass(i32 %x31, i32 %b)
  %x32 = freeze i32 undef
  %p32 = call i32 @pass(i32 %x32, i32 %b)
  %x33 = freeze i32 undef
  %p33 = call i32 @pass(i32 %x33, i32 %b)
  %x34 = freeze i32 undef
  %p34 = call i32 @pass(i32 %x34, i32 %b)
  %x35 = freeze i32 undef
  %p35 = call i32 @pass(i32 %x35, i32 %b)
  %d0 = sub i32 %p0, %x0
  %s0 = add i32 %a, %d0
  %d1 = sub i32 %p1, %x1
  %s1 = add i32 %s0, %d1
  %d2 = sub i32 %p2, %x2
  %s2 = add i32 %s1, %d2
  %d3 = sub i32 %p3, %x3
  %s3 = add i32 %s2, %d3
  %d4 = sub i32 %p4, %x4
  %s4 = add i32 %s3, %d4
  %d5 = sub i32 %p5, %x5
  %s5 = add i32 %s4, %d5
  %d6 = sub i32 %p6, %x6
  %s6 = add i32 %s5, %d6
  %d7 = sub i32 %p7, %x7
  %s7 = add i32 %s6, %d7
  %d8 = sub i32 %p8, %x8
  %s8 = add i32 %s7, %d8
  %d9 = sub i32 %p9, %x9
  %s9 = add i32 %s8, %d9
  %d10 = sub i32 %p10, %x10
  %s10 = add i32 %s9, %d10
  %d11 = sub i32 %p11, %x11
  %s11 = add i32 %s10, %d11
  %d12 = sub i32 %p12, %x12
  %s12 = add i32 %s11, %d12
  %d13 = sub i32 %p13, %x13
  %s13 = add i32 %s12, %d13
  %d14 = sub i32 %p14, %x14
  %s14 = add i32 %s13, %d14
  %d15 = sub i32 %p15, %x15
  %s15 = add i32 %s14, %d15
  %d16 = sub i32 %p16, %x16
  %s16 = add i32 %s15, %d16
  %d17 = sub i32 %p17, %x17
  %s17 = add i32 %s16, %d17
  %d18 = sub i32 %p18, %x18
  %s18 = add i32 %s17, %d18
  %d19 = sub i32 %p19, %x19
  %s19 = add i32 %s18, %d19
  %d20 = sub i32 %p20, %x20
  %s20 = add i32 %s19, %d20
  %d21 = sub i32 %p21, %x21
  %s21 = add i32 %s20, %d21
  %d22 = sub i32 %p22, %x22
  %s22 = add i32 %s21, %d22
  %d23 = sub i32 %p23, %x23
  %s23 = add i32 %s22, %d23
  %d24 = sub i32 %p24, %x24
  %s24 = add i32 %s23, %d24
  %d25 = sub i32 %p25, %x25
  %s25 = add i32 %s24, %d25
  %d26 = sub i32 %p26, %x26
  %s26 = add i32 %s25, %d26
  %d27 = sub i32 %p27, %x27
  %s27 = add i32 %s26, %d27
  %d28 = sub i32 %p28, %x28
  %s28 = add i32 %s27, %d28
  %d29 = sub i32 %p29, %x29
  %s29 = add i32 %s28, %d29
  %d30 = sub i32 %p30, %x30
  %s30 = add i32 %s29, %d30
  %d31 = sub i32 %p31, %x31
  %s31 = add i32 %s30, %d31
  %d32 = sub i32 %p32, %x32
  %s32 = add i32 %s31, %d32
  %d33 = sub i32 %p33, %x33
  %s33 = add i32 %s32, %d33
  %d34 = sub i32 %p34, %x34
  %s34 = add i32 %s33, %d34
  %d35 = sub i32 %p35, %x35
  %s35 = add i32 %s34, %d35
  ret i32 %s35
}

define i32 @frozen_argument(i32 %a, i32 %b, i32 %t) {
  %x = freeze i32 undef
  %passed = call i32 @pass(i32 %x, i32 0)
  %product = mul i32 %a, %b
  %one = xor i32 %product, %x
  %two = xor i32 %one, %passed
  ret i32 %two
}

define i32 @undefined_argument(i32 %a, i32 %b, i32 %t) {
  %first = call i32 @first(i32 %a, i32 undef)
  ret i32 %first
}

define i32 @undefined_address(i32 %a, i32 %b, i32 %t) {
  %negative = icmp slt i32 %t, 0
  br i1 %negative, label %safe, label %never
never:
  %value = load i32, ptr undef
  store i32 %value, ptr poison
  ret i32 %value
safe:
  %sum = add i32 %a, %b
  ret i32 %sum
}

define i32 @select_undef(i32 %a, i32 %b, i32 %t) {
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 undef
  ret i32 %x
}

define i32 @select_poison(i32 %a, i32 %b, i32 %t) {
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 poison
  ret i32 %x
}

define i32 @select_frozen(i32 %a, i32 %b, i32 %t) {
  %frozen = freeze i32 undef
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %frozen
  ret i32 %x
}

define i32 @select_shifted(i32 %a, i32 %b, i32 %t) {
  %shifted = shl i32 %b, 32
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %shifted
  ret i32 %x
}

; Here, an instruction calculates %shifted when the program runs, so no value is
; undefined in the machine code. This test also passes without the replacement
; of undefined values by 0. It shows that a `select` rule may read
; such a value twice.
define i32 @select_shifted_by_operand(i32 %a, i32 %b, i32 %t) {
  %far = or i32 %b, 32
  %shifted = shl i32 %b, %far
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %shifted
  ret i32 %x
}

define i32 @select_i8(i32 %a, i32 %b, i32 %t) {
  %narrow = trunc i32 %a to i8
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i8 %narrow, i8 undef
  %wide = zext i8 %x to i32
  ret i32 %wide
}

define i32 @select_i16(i32 %a, i32 %b, i32 %t) {
  %narrow = trunc i32 %a to i16
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i16 %narrow, i16 undef
  %wide = zext i16 %x to i32
  ret i32 %wide
}

define i32 @select_i1(i32 %a, i32 %b, i32 %t) {
  %narrow = trunc i32 %a to i1
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i1 %narrow, i1 undef
  %wide = zext i1 %x to i32
  ret i32 %wide
}

define i32 @select_pointer(i32 %a, i32 %b, i32 %t) {
  %pointer = inttoptr i32 %a to ptr
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, ptr %pointer, ptr undef
  %number = ptrtoint ptr %x to i32
  ret i32 %number
}

define i32 @select_i64(i32 %a, i32 %b, i32 %t) {
  %a.wide = zext i32 %a to i64
  %b.wide = zext i32 %b to i64
  %b.high = shl i64 %b.wide, 32
  %both = or i64 %a.wide, %b.high
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i64 %both, i64 undef
  %x.high = lshr i64 %x, 32
  %low = trunc i64 %x to i32
  %high = trunc i64 %x.high to i32
  %result = sub i32 %low, %high
  ret i32 %result
}

define i32 @select_half(i32 %a, i32 %b, i32 %t) {
  %a.wide = zext i32 %a to i64
  %b.wide = zext i32 %b to i64
  %b.high = shl i64 %b.wide, 32
  %both = or i64 %a.wide, %b.high
  %undefined.high = shl i64 undef, 32
  %half = or i64 %a.wide, %undefined.high
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i64 %both, i64 %half
  %x.high = lshr i64 %x, 32
  %low = trunc i64 %x to i32
  %high = trunc i64 %x.high to i32
  %result = sub i32 %low, %high
  ret i32 %result
}

define i32 @select_phi(i32 %a, i32 %b, i32 %t) {
  %odd = trunc i32 %b to i1
  br i1 %odd, label %left, label %right
left:
  br label %join
right:
  br label %join
join:
  %either = phi i32 [ undef, %left ], [ undef, %right ]
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %either
  ret i32 %x
}

define i32 @select_one_input(i32 %a, i32 %b, i32 %t) {
  %odd = trunc i32 %b to i1
  br i1 %odd, label %left, label %right
left:
  br label %join
right:
  br label %join
join:
  %either = phi i32 [ undef, %left ], [ %b, %right ]
  %moved = xor i32 %t, 341
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %either
  ret i32 %x
}

; On ARM and toymixed, the register of the last operand becomes the result's.
define i32 @select_tied(i32 %a, i32 %b, i32 %t) {
  %chosen = icmp ne i32 %t, 0
  %x = select i1 %chosen, i32 %a, i32 undef
  ret i32 %x
}

define i32 @select_tied_phi(i32 %a, i32 %b, i32 %t) {
  %odd = trunc i32 %b to i1
  br i1 %odd, label %left, label %right
left:
  br label %join
right:
  br label %join
join:
  %either = phi i32 [ undef, %left ], [ poison, %right ]
  %chosen = icmp ne i32 %t, 0
  %x = select i1 %chosen, i32 %a, i32 %either
  ret i32 %x
}

; The rule `select_by_parts` uses the last operand twice, and `sub_shl_sub` fits
; only one of these uses. Both must still see the same number.
define i32 @select_shifted_by_parts(i32 %a, i32 %b, i32 %t) {
  %far = or i32 %t, 33
  %shifted = shl i32 %b, %far
  %moved = xor i32 %t, 340
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %shifted
  ret i32 %x
}

define i32 @select_shifted_by_itself(i32 %a, i32 %b, i32 %t) {
  %shifted = shl i32 %b, %b
  %moved = xor i32 %t, 340
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %shifted
  ret i32 %x
}

; Another rule makes the pattern of `select_by_parts` here.
define i32 @select_shifted_nested(i32 %a, i32 %b, i32 %t) {
  %far = or i32 %b, 32
  %shifted = shl i32 %b, %far
  %moved = xor i32 %t, 342
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %shifted
  ret i32 %x
}

; The rule `select_once` uses the last operand once, and `masked_shl` calculates
; it together with the operation around it.
define i32 @select_shifted_once(i32 %a, i32 %b, i32 %t) {
  %far = or i32 %t, 33
  %shifted = shl i32 %b, %far
  %moved = xor i32 %t, 343
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %shifted
  ret i32 %x
}

; The same for `add_select_once`, where the select is inside of another operation.
define i32 @select_inside_sum(i32 %a, i32 %b, i32 %t) {
  %far = or i32 %t, 33
  %shifted = shl i32 %b, %far
  %moved = xor i32 %t, 344
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 %shifted
  %sum = add i32 %x, %b
  ret i32 %sum
}

; An undefined value is not a constant for the rule: all uses must see the same.
; LLVM's combining removes this select, so only -O0 reaches the rule.
define i32 @select_undefined_by_parts(i32 %a, i32 %b, i32 %t) {
  %moved = xor i32 %t, 340
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 undef
  ret i32 %x
}

define i32 @select_constant_by_parts(i32 %a, i32 %b, i32 %t) {
  %moved = xor i32 %t, 340
  %negative = icmp slt i32 %moved, 0
  %x = select i1 %negative, i32 %a, i32 7
  ret i32 %x
}

; For a shift by 32 or more, the index is undefined, and the result does not use
; the element. LLVM still accesses one, which must be in the vector. The rule
; `index_of_4` gives an index after the vector, if LLVM's limit allows it.

; Reads through a copy of the vector on the stack. The program uses some number
; that it reads, so LLVM cannot leave the read out.
define i32 @index_read(i32 %a, i32 %b, i32 %t) {
  %memory = alloca <4 x i32>
  %kept = alloca i32
  store volatile <4 x i32> <i32 5, i32 6, i32 7, i32 8>, ptr %memory
  %vector = load volatile <4 x i32>, ptr %memory
  %moved = xor i32 %b, 340
  %index = shl i32 %moved, %t
  %element = extractelement <4 x i32> %vector, i32 %index
  %frozen = freeze i32 %element
  store volatile i32 %frozen, ptr %kept
  %far = icmp ugt i32 %t, 31
  %x = select i1 %far, i32 %a, i32 %element
  ret i32 %x
}

; LLVM reads only the element here.
define i32 @index_read_loaded(i32 %a, i32 %b, i32 %t) {
  %memory = alloca <4 x i32>
  %kept = alloca i32
  store volatile <4 x i32> <i32 5, i32 6, i32 7, i32 8>, ptr %memory
  %vector = load <4 x i32>, ptr %memory
  %moved = xor i32 %b, 340
  %index = shl i32 %moved, %t
  %element = extractelement <4 x i32> %vector, i32 %index
  %frozen = freeze i32 %element
  store volatile i32 %frozen, ptr %kept
  %far = icmp ugt i32 %t, 31
  %x = select i1 %far, i32 %a, i32 %element
  ret i32 %x
}

; An `or` of 16 words.
define i32 @any(ptr %words) noinline {
start:
  br label %next
next:
  %i = phi i32 [ 0, %start ], [ %after, %next ]
  %old = phi i32 [ 0, %start ], [ %new, %next ]
  %address = getelementptr i32, ptr %words, i32 %i
  %word = load volatile i32, ptr %address
  %new = or i32 %old, %word
  %after = add i32 %i, 1
  %more = icmp ult i32 %after, 16
  br i1 %more, label %next, label %end
end:
  ret i32 %new
}

; A write next to the vector changes `%below` or `%above`.
define i32 @index_write(i32 %a, i32 %b, i32 %t) {
  %below = alloca <16 x i32>
  %memory = alloca <4 x i32>
  %above = alloca <16 x i32>
  store volatile <16 x i32> zeroinitializer, ptr %below
  store volatile <4 x i32> zeroinitializer, ptr %memory
  store volatile <16 x i32> zeroinitializer, ptr %above
  %vector = load volatile <4 x i32>, ptr %memory
  %moved = xor i32 %b, 340
  %index = shl i32 %moved, %t
  %changed = insertelement <4 x i32> %vector, i32 %a, i32 %index
  %far = icmp ugt i32 %t, 31
  %chosen = select i1 %far, <4 x i32> %vector, <4 x i32> %changed
  store volatile <4 x i32> %chosen, ptr %memory
  %one = call i32 @any(ptr %below)
  %two = call i32 @any(ptr %above)
  %near = or i32 %one, %two
  %first = load volatile i32, ptr %memory
  %nothing = or i32 %near, %first
  %x = xor i32 %a, %nothing
  ret i32 %x
}
