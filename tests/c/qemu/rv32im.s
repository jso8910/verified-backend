# uint32_t vb_syscall(uint32_t number, uint32_t a, uint32_t b, uint32_t c)
.text
.globl vb_syscall
vb_syscall:
    mv a7, a0
    mv a0, a1
    mv a1, a2
    mv a2, a3
    .4byte 0x00000073  # ecall, which the specification leaves out
    ret
