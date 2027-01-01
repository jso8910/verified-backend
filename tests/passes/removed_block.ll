; The backend removes the block `dead` after it has printed `user`, which has its address.
; RISC-V's and ARM's backends run all passes on LLVM IR before they select instructions of any
; function, because such a block was a problem for them. Ours do not.
@one = global i32 1
@two = global i32 2
define ptr @user() {
  %a = load i32, ptr @one
  %b = add i32 %a, 1
  store i32 %b, ptr @two
  ret ptr blockaddress(@later, %dead)
}
define i32 @later(i32 %x) {
entry:
  %a = load i32, ptr @one
  store i32 %a, ptr @two
  ret i32 %a
dead:
  store i32 7, ptr @two
  ret i32 7
}
