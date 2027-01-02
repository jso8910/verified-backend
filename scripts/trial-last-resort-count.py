"""Counts last resorts that won against a rule, and the seconds to compile tests/c."""
import collections, glob, os, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor

isa, clang, library, less, *versions = sys.argv[1:]
KINDS = ["in register", "rule", "addition", "opposite", "select", "opposite select", "branch", "copy"]
COMMON = ["-std=gnu17", "-ffreestanding", "-fomit-frame-pointer", "-S", "-Itests/libc/include"]

def compile(job):
    version, file, level = job
    name = f"-vb{isa}-test-last-resort"
    command = ["/usr/bin/env", "bash", "-c", 'TIMEFORMAT="VBTIME %U"; time timeout 300 "$@"', "-", clang, f"--target=vb{isa}"]
    for option in (f"-vb{isa}-rules={library}", f"{name}={version}", f"{name}-less={less}", f"{name}-count"):
        command += ["-mllvm", option]
    with tempfile.NamedTemporaryFile("r", suffix=".s") as out:
        run = subprocess.run([*command, level, *COMMON, "-o", out.name, file], stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True)
        text = out.read()
    if run.returncode:
        return job, None, run.stderr[-300:]
    lines = run.stderr.split("\n")
    wins = collections.Counter(int(l.split()[1]) for l in lines if l.startswith("VBTRIAL "))
    seconds = sum(float(l.split()[1]) for l in lines if l.startswith("VBTIME "))
    instructions = sum(1 for l in text.split("\n") if l[:1] == "\t" and l[1:2].isalpha())
    return job, (wins, seconds, instructions, text), ""

files = sorted(glob.glob("tests/c/*.c"))
jobs = [(v, f, l) for f in files for l in ("-O2", "-Os") for v in versions]
with ThreadPoolExecutor(4) as pool:
    results = {job: (numbers, error) for job, numbers, error in pool.map(compile, jobs)}
for job, (numbers, error) in results.items():
    if numbers is None:
        print("does not compile:", *job, error.replace("\n", " "))
bad = {(f, l) for (_, f, l), (numbers, _) in results.items() if numbers is None}
print(f"tests/c without {len(bad)}: version, last resorts that won against a rule, by kind, seconds, instructions")
for level in ("-O2", "-Os"):
    for v in versions:
        good = [results[v, f, level][0] for f in files if (f, level) not in bad]
        wins = sum((g[0] for g in good), collections.Counter())
        kinds = ", ".join(f"{KINDS[k]} {n}" for k, n in sorted(wins.items()))
        print(f"| {isa} {level} {v} | {sum(wins.values())} | {kinds} | {sum(g[1] for g in good):.1f} s | {sum(g[2] for g in good)} |")
if "VB_SHOW" in os.environ:
    for (v, f, l), (numbers, _) in results.items():
        if numbers:
            os.makedirs(f"trial-code/{v}", exist_ok=True)
            with open(f"trial-code/{v}/{os.path.basename(f)}{l}.s", "w") as out:
                out.write(numbers[3])
