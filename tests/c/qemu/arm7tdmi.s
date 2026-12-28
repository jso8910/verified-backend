@ uint32_t vb_syscall(uint32_t number, uint32_t a, uint32_t b, uint32_t c)
.text
.globl vb_syscall
vb_syscall:
    mov r12, r7
    mov r7, r0
    mov r0, r1
    mov r1, r2
    mov r2, r3
    .4byte 0xef000000  @ svc #0, which the specification leaves out
    mov r7, r12
    bx lr
