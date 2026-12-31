# A small C library

The few functions of the C library that the programs of others need: [Embench](../embench), GCC's torture tests, TACLeBench and the [applications](../applications). It is linked with all test programs. There is no file system, and output goes to the simulator or QEMU, through [runtime.c](../c/runtime.c).

It is only for tests. A function that cannot handle its arguments calls `abort`, which ends the program with status 134.

`library.c` and `library_wide.c` in [tests/c](../c) compare it with the C library of the host.
