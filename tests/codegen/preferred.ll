; An object of unknown size, which needs a frame pointer, and an address.
@number = global i32 1000

define i32 @same(i32 %a) {
  ret i32 %a
}

define i32 @sum(i32 %size) {
  %object = alloca i8, i32 %size, align 4
  store i32 %size, ptr %object
  %loaded = load i32, ptr @number
  %other = call i32 @same(i32 %loaded)
  %own = load i32, ptr %object
  %sum = add i32 %own, %other
  ret i32 %sum
}
