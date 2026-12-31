#!/usr/bin/env python3
"""Prints the hand-written rules of an ISA that stoke-trial can make cheaper.

cheaper.py ISA: select rules with three or more instructions that calculate a value. The
trial knows only $a to $d and #c to #e, so the pattern's names change."""
import re
import sys

text = open(f"tests/unproved-rules/{sys.argv[1]}.rules").read()
for rule in re.split(r"\n(?=select |rewrite )", text):
    lines = [l for l in rule.split("\n") if l.strip() and not l.strip().startswith(";")]
    if not lines or not lines[0].startswith("select "):
        continue
    steps = [l for l in lines[2:] if not l.strip().startswith("if ")]
    pattern = lines[1]
    if len(steps) < 3 or re.search(r"\(branch|\(store|@", pattern):
        continue
    out = "\n".join(lines)
    for sign, known in [("$", "abcd"), ("#", "cde")]:
        names = list(dict.fromkeys(re.findall(re.escape(sign) + r"(\w+)", pattern)))
        free = [n for n in known if n not in names]
        for name in names:
            if name in known:
                continue
            new = free.pop(0)
            # Other values may have the new name already.
            out = re.sub(rf"\${new}\b", f"$old_{new}", out) if sign == "$" else out
            if sign == "$":
                out = re.sub(rf"\${name}\b", f"${new}", out)
            else:
                head, *rest = out.split("\n")
                rest = [re.sub(rf"(?<![\w$%@.=]){name}(?![\w=(])|(?<==){name}(?![\w=(])", new, l) for l in rest]
                out = "\n".join([head, *rest])
    print(out + "\n")
