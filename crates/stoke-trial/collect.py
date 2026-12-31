#!/usr/bin/env python3
"""Writes the best found rule for each entry, as a rule file for each ISA, for `vb prove`.

collect.py FOLDER FILE...: a file is one that table.py reads. In a name such as
a-cheaper-toymin.jsonl or toymin-60.jsonl, one part is the ISA."""
import json
import re
import sys

ISAS = "toymin toyshort toyflags toymixed rv32im or1k lanai".split()
best = {}
for file in sys.argv[2:]:
    for line in open(file):
        part = file.split("/")[-1].removesuffix(".jsonl")
        if line.startswith("RESULT "):
            _, part, line = line.split(" ", 2)
        if not line.startswith("{"):
            continue
        one = json.loads(line)
        isa = next(p for p in part.split("-") if p in ISAS)
        # The first one of a cheaper search is what it started from.
        for rule in one.get("found", [])[1 if "cheaper" in part else 0 :]:
            text = rule["rule"].strip().split("\n")
            key = (isa, "\n".join(l for l in text[1:] if re.match(r"\s*(\(|if )", l)))
            order = (rule["cycles"], rule["instructions"])
            if key not in best or order < best[key][0]:
                best[key] = (order, text[1:])
for isa in ISAS:
    rules = [text for (i, _), (_, text) in sorted(best.items()) if i == isa]
    if rules:
        with open(f"{sys.argv[1]}/{isa}.rules", "w") as out:
            out.write("\n\n".join("\n".join([f"select found_{n}", *text]) for n, text in enumerate(rules)) + "\n")
