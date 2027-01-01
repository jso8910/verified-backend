"""Counts accesses to the stack frame in tests/c: saves, spills, reloads and objects there."""
import glob, os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

isa, clang, library, *versions = sys.argv[1:]
MATURE = {"rv32im": ["--target=riscv32-unknown-elf", "-march=rv32im", "-mabi=ilp32"],
          "arm7tdmi": ["--target=armv4t-none-elf", "-mabi=aapcs", "-mcpu=arm7tdmi", "-marm", "-mfloat-abi=soft"]}
COMMON = ["-std=gnu17", "-ffreestanding", "-fomit-frame-pointer", "-S", "-o", "-", "-Itests/libc/include"]
SP = r"\(sp\)|\[sp|\(r1\)|\[%?sp|\(%?sp\)"

def count(text):
    """Accesses through the stack pointer, and all instructions."""
    accesses = instructions = 0
    for line in text.split("\n"):
        line = re.split(r"\s[#@!;]\s|//", line)[0]
        if not re.match(r"\s+[a-z]", line):
            continue
        instructions += 1
        registers = re.search(r"\{(.*)\}", line)
        if registers and re.search(r"^\s+(push|pop|ldm|stm)", line) and re.search(r"push|pop|\bsp\b", line):
            for part in registers[1].split(","):
                ends = [int(n) for n in re.findall(r"r(\d+)", part)]
                accesses += ends[1] - ends[0] + 1 if len(ends) == 2 else 1
        elif re.search(SP, line):
            accesses += 1
    return accesses, instructions

def compile(job):
    version, file, level = job
    if version == "clang":
        command = ["clang", *MATURE[isa]]
    elif version == "clang-gisel":
        command = ["clang", *MATURE[isa], "-fglobal-isel", "-Wno-global-isel", "-mllvm", "-global-isel-abort=2"]
    else:
        command = [clang, f"--target=vb{isa}", "-mllvm", f"-vb{isa}-rules={library}"]
        if "+" in version:
            command += ["-mllvm", f"-vb{isa}-test-again={version.split('+')[1]}"]
    run = subprocess.run(["timeout", "120", *command, level, *COMMON, file], stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True)
    if run.returncode:
        return job, None, run.stderr[-300:]
    return job, count(run.stdout), ""

files = sorted(glob.glob("tests/c/*.c"))
versions += ["clang", "clang-gisel"] if isa in MATURE else []
jobs = [(v, f, l) for v in versions for f in files for l in ("-O2", "-Os")]
with ThreadPoolExecutor(int(os.environ.get("VB_JOBS", 4))) as pool:
    results = {job: (numbers, error) for job, numbers, error in pool.map(compile, jobs)}
bad = {(f, l) for (v, f, l), (numbers, _) in results.items() if numbers is None}
for (v, f, l), (numbers, error) in results.items():
    if numbers is None:
        print("does not compile:", v, f, l, error.replace("\n", " "))
print(f"tests/c without {len(bad)} that not all compile: accesses through sp, instructions")
for level in ("-O2", "-Os"):
    for v in versions:
        good = [results[v, f, level][0] for f in files if (f, level) not in bad]
        print(f"| {isa} {level} {v} | {sum(a for a, _ in good)} | {sum(i for _, i in good)} |")
print("accesses at -O2 in each file:", *versions)
for f in files:
    if (f, "-O2") not in bad:
        print(os.path.basename(f), *(results[v, f, "-O2"][0][0] for v in versions))
