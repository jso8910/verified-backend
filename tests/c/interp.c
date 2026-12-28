/* Tiny stack-machine bytecode interpreter with calls, branches, and memory slots. */
#include "runtime.h"

enum {
    OP_HALT = 0,
    OP_PUSH,   /* 1-byte unsigned immediate */
    OP_ADD,
    OP_SUB,
    OP_MUL,
    OP_XOR,
    OP_SHL,
    OP_SHR,
    OP_DUP,
    OP_SWAP,
    OP_DROP,
    OP_LOAD,   /* 1-byte slot index */
    OP_STORE,  /* 1-byte slot index */
    OP_JMP,    /* 1-byte target pc */
    OP_JZ,     /* 1-byte target pc */
    OP_CALL,   /* 1-byte target pc */
    OP_RET
};

static VB_NOINLINE uint32_t vm_run(const uint8_t *code, size_t len, uint32_t arg) {
    uint32_t stack[32];
    uint32_t calls[16];
    uint32_t mem[8];
    size_t sp = 0u;
    size_t csp = 0u;
    size_t pc = 0u;
    uint32_t steps = 0u;

    memset(mem, 0, sizeof mem);
    mem[0] = arg;

    while (pc < len && steps < 2000u) {
        steps++;
        uint8_t op = code[pc++];
        switch (op) {
        case OP_HALT:
            return (sp > 0u) ? stack[sp - 1u] : 0u;
        case OP_PUSH:
            stack[sp++] = code[pc++];
            break;
        case OP_ADD:
            sp--;
            stack[sp - 1u] += stack[sp];
            break;
        case OP_SUB:
            sp--;
            stack[sp - 1u] -= stack[sp];
            break;
        case OP_MUL:
            sp--;
            stack[sp - 1u] *= stack[sp];
            break;
        case OP_XOR:
            sp--;
            stack[sp - 1u] ^= stack[sp];
            break;
        case OP_SHL: {
            sp--;
            uint32_t amt = stack[sp] & 31u;
            stack[sp - 1u] <<= amt;
            break;
        }
        case OP_SHR: {
            sp--;
            uint32_t amt = stack[sp] & 31u;
            stack[sp - 1u] >>= amt;
            break;
        }
        case OP_DUP:
            stack[sp] = stack[sp - 1u];
            sp++;
            break;
        case OP_SWAP: {
            uint32_t t = stack[sp - 1u];
            stack[sp - 1u] = stack[sp - 2u];
            stack[sp - 2u] = t;
            break;
        }
        case OP_DROP:
            sp--;
            break;
        case OP_LOAD:
            stack[sp++] = mem[code[pc++] & 7u];
            break;
        case OP_STORE:
            mem[code[pc++] & 7u] = stack[--sp];
            break;
        case OP_JMP:
            pc = code[pc];
            break;
        case OP_JZ: {
            uint8_t target = code[pc++];
            if (stack[--sp] == 0u) {
                pc = target;
            }
            break;
        }
        case OP_CALL: {
            uint8_t target = code[pc++];
            calls[csp++] = (uint32_t)pc;
            pc = target;
            break;
        }
        case OP_RET:
            pc = calls[--csp];
            break;
        default:
            return 0xdeadbeefu;
        }
    }
    return 0xbadc0de0u;
}

int main(void) {
    /* Program 1: factorial(mem[0]). mem[1] = acc. */
    static const uint8_t prog_fact[] = {
        /* 0  */ OP_PUSH, 1, OP_STORE, 1,
        /* 4  */ OP_LOAD, 0, OP_JZ, 24,
        /* 8  */ OP_LOAD, 1, OP_LOAD, 0, OP_MUL, OP_STORE, 1,
        /* 15 */ OP_LOAD, 0, OP_PUSH, 1, OP_SUB, OP_STORE, 0,
        /* 22 */ OP_JMP, 4,
        /* 24 */ OP_LOAD, 1, OP_HALT
    };

    /* Program 2: iterative fib(mem[0]). mem[1] = a, mem[2] = b. */
    static const uint8_t prog_fib[] = {
        /* 0  */ OP_PUSH, 0, OP_STORE, 1,
        /* 4  */ OP_PUSH, 1, OP_STORE, 2,
        /* 8  */ OP_LOAD, 0, OP_JZ, 34,
        /* 12 */ OP_LOAD, 1, OP_LOAD, 2, OP_DUP, OP_STORE, 1,
        /* 19 */ OP_ADD, OP_STORE, 2,
        /* 22 */ OP_LOAD, 0, OP_PUSH, 1, OP_SUB, OP_STORE, 0,
        /* 29 */ OP_PUSH, 0, OP_DROP,
        /* 32 */ OP_JMP, 8,
        /* 34 */ OP_LOAD, 1, OP_HALT
    };

    /* Program 3: sum for i = 0..mem[0]-1 of call sub(i), sub(x) = (x*x) ^ (x<<3). */
    static const uint8_t prog_call[] = {
        /* 0  */ OP_PUSH, 0, OP_STORE, 1,    /* sum = 0 */
        /* 4  */ OP_LOAD, 0, OP_JZ, 26,
        /* 8  */ OP_LOAD, 0, OP_PUSH, 1, OP_SUB, OP_STORE, 0,
        /* 15 */ OP_LOAD, 0, OP_CALL, 29,
        /* 19 */ OP_LOAD, 1, OP_ADD, OP_STORE, 1,
        /* 24 */ OP_JMP, 4,
        /* 26 */ OP_LOAD, 1, OP_HALT,
        /* 29 */ OP_DUP, OP_DUP, OP_MUL, OP_SWAP, OP_PUSH, 3, OP_SHL, OP_XOR, OP_RET
    };

    uint32_t f10 = vm_run(prog_fact, sizeof prog_fact, vb_u32(10u));
    uint32_t fib16 = vm_run(prog_fib, sizeof prog_fib, vb_u32(16u));
    uint32_t sum32 = vm_run(prog_call, sizeof prog_call, vb_u32(32u));

    vb_hex32_nl(f10);
    vb_hex32_nl(fib16);
    vb_hex32_nl(sum32);
    return 0;
}
