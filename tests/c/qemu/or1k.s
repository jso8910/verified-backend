# uint32_t vb_syscall(uint32_t number, uint32_t a, uint32_t b, uint32_t c)
.text
.globl vb_syscall
vb_syscall:
    l.ori r11, r3, 0
    l.ori r3, r4, 0
    l.ori r4, r5, 0
    l.ori r5, r6, 0
    .4byte 0x20000001  # l.sys 1, which the specification leaves out
    l.jr r9
    l.nop 0
