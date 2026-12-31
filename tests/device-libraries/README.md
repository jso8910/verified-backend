# Device libraries

Libraries that real devices use, each with a small program of our own that uses it like a device would. `scripts/fetch-programs.sh` downloads each library at a fixed revision, only the files that are needed. This folder has no code of others.

| Program | Library | What the program does |
|---|---|---|
| `cmsis-dsp` | [CMSIS-DSP](https://github.com/ARM-software/CMSIS-DSP), signal processing | Filters the speed of a motor, and controls its power, in fixed point |
| `cmsis-nn` | [CMSIS-NN](https://github.com/ARM-software/CMSIS-NN), neural networks | Classifies small images with 8-bit numbers and random weights |
| `heatshrink` | [heatshrink](https://github.com/atomicobject/heatshrink), compression | Compresses the log of a sensor, and decompresses it |
| `jsmn` | [jsmn](https://github.com/zserge/jsmn), reads JSON | Reads the settings of a thermostat, and finds and converts values |
| `libcanard` | [libcanard](https://github.com/OpenCyphal/libcanard), messages on a CAN bus | Two devices exchange measurements, requests and answers |
| `littlefs` | [littlefs](https://github.com/littlefs-project/littlefs), a file system for flash memory | Counts starts, replaces settings, writes logs and removes old ones, on a disk in memory |
| `lwip` | [lwIP](https://github.com/lwip-tcpip/lwip), TCP and UDP | Sends measurements with UDP, and a page with TCP, to itself |
| `micro-ecc` | [micro-ecc](https://github.com/kmackay/micro-ecc) 1.1, signatures with elliptic curves | Signs a message once, with P-192 |
| `monocypher` | [Monocypher](https://github.com/LoupVaillant/Monocypher), cryptography | Encrypts and decrypts messages with ChaCha20 and Poly1305, and refuses changed ones |
| `printf` | [printf](https://github.com/mpaland/printf) by Marco Paland | Writes the lines of a log, without floating point |

The test `device_libraries` compiles them at `-O0`, `-O1`, `-O2` and `-Os`, or [some of these](../../docs/testing.md#short-and-complete-versions). They run in the simulator, and in QEMU if it has the ISA. `suites.rs` in `crates/cli/tests/mc` has their files and options.

- **What a program prints** must be the same as on the host. So it must not depend on the byte order or on the size of `long` and pointers.
- **`micro-ecc` and `monocypher`** also compare their results with official test vectors: RFC 6979, section A.2.3, and RFC 8439, section 2.8.2.
- **littlefs puts files at other places on the disk of a big-endian machine,** because `lfs->seed` depends on the byte order. So only the contents of the files are compared.
- **micro-ecc signs only once, and with P-192,** because P-256, or P-192 with a check of the signature, needs more than 200 million instructions on ISAs without a multiplication instruction. Programs above that [are not measured](../../docs/testing.md#benchmark-programs).
- **micro-ecc stays at version 1.1.** The newest revision has inline assembly, which our compilers refuse. It is empty, and only keeps Clang from an optimization.
- **Both CMSIS libraries** use their portable C code, without special instructions of ARM processors.
- **CMSIS-NN is compiled with its option `CMSIS_NN_USE_SINGLE_ROUNDING`.** Its usual way to round gives wrong results on big-endian machines, because it expects the low half of a number first.
- `REPEATS` in each program says how long it runs.
