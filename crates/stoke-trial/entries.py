#!/usr/bin/env python3
"""Prints the options for stoke-trial with the open entries of a run with only the search.

entries.py REPORT: reads its report.txt. Leaves out what is about certain registers."""
import re
import sys

ONE = "abs ctlz cttz ctlznz cttznz ctls ctpop bswap bitreverse load8s load16s sext8 sext16".split()
THREE = "fshl fshr bfxu bfxs".split()
text = open(sys.argv[1]).read().split("Open entries:")[1].split("Found, but left out")[0]
for line in text.splitlines():
    if found := re.match(r"- `select` on `(\w+)` \(\w+, open\)", line):
        print("--entry", f"(select ({found[1]} $a $b) $c $d)", sep="\n")
    elif found := re.match(r"- `(\w+)` \(\w+, open\)", line):
        name = found[1]
        operands = "$a" if name in ONE else "$a $b $c" if name in THREE else "$a $b"
        print("--entry", f"({name} {operands})", sep="\n")
