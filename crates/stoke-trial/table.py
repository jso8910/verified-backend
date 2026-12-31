#!/usr/bin/env python3
"""Adds up the results of stoke-trial for each entry: table.py [--rules] FILE...

A file has lines of JSON, or a log of series.sh with RESULT lines."""
import collections
import json
import sys

files = [f for f in sys.argv[1:] if f != "--rules"]
all_ = collections.OrderedDict()
for file in files:
    for line in open(file):
        part = file.split("/")[-1].removesuffix(".jsonl")
        if line.startswith("RESULT "):
            _, part, line = line.split(" ", 2)
        if line.startswith("{"):
            one = json.loads(line)
            all_.setdefault((part, one["entry"]), []).append(one)
for (part, entry), runs in sorted(all_.items()):
    if errors := [r["error"] for r in runs if "error" in r]:
        print(f"{part} | {entry} | ERROR {errors[0][:200]}")
        continue
    is_cheaper = "cheaper" in part
    least = lambda rules: min(rules, key=lambda r: (r["cycles"], r["instructions"]))
    found = [r for r in runs if len(r["found"]) > is_cheaper]
    known = [(r["cycles"], r["instructions"]) for r in runs[0]["found"][:1] if is_cheaper]
    known = known or sorted((r["cycles"], r["instructions"]) for r in runs[0]["written"])[:1]
    known = f"{known[0][0]}c {known[0][1]}i" if known else "none"
    seeds = " ".join(
        f"s{r['seed']}:" + (f"{r['found'][-1]['cycles']}c@{r['found'][-1]['seconds']:.0f}s" if r in found else "-")
        for r in sorted(runs, key=lambda r: r["seed"])
    )
    steps = sum(r["steps"] for r in runs) / 1e6
    unknown = sum(r["unknown"] for r in runs)
    print(f"{part} | {entry} | known {known} | {len(found)}/{len(runs)} | {seeds} | {steps:.0f}M steps, {unknown} undecided")
    if found and "--rules" in sys.argv:
        rule = least([r["found"][-1] for r in found])["rule"]
        print("    " + "; ".join(l.strip() for l in rule.splitlines()[1:]))
