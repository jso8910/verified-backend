"""Trial only. Sums samples of icount -s by function and by part.
  profile.py SAMPLES BINARY [inner]"""
import collections, re, subprocess, sys
samples, binary = sys.argv[1:3]
count = collections.Counter(); other = collections.Counter()
for line in open(samples):
    offset, file = line.split(maxsplit=1)
    if file.strip().endswith(binary.split('/')[-1]): count[offset] += 1
    else: other[(offset, file.strip().split('/')[-1])] += 1
# File offsets to addresses.
segments = [tuple(int(x, 16) for x in m.groups()) for m in re.finditer(r'LOAD\s+(0x\w+) (0x\w+) 0x\w+ (0x\w+)', subprocess.run(['readelf', '-lW', binary], capture_output=True, text=True).stdout)]
def address(offset):
    o = int(offset, 16)
    return next(hex(o - a + v) for a, v, n in segments if a <= o < a + n)
places = list(count)
text = subprocess.run(['llvm-addr2line', '-a', '-i', '-f', '-C', '-e', binary], input='\n'.join(map(address, places)), capture_output=True, text=True).stdout
stacks, now = [], None
for line in text.splitlines():
    if line.startswith('0x') : now = []; stacks.append(now); names = True
    elif names: now.append(line); names = False
    else: now[-1] += ' @' + '/'.join(line.split('/')[-2:]); names = True
libc = {}
if other:
    names = subprocess.run(['nm', '-D', '--defined-only', '/usr/lib/libc.so.6'], capture_output=True, text=True).stdout.split('\n')
    table = sorted((int(l.split()[0], 16), l.split()[2]) for l in names if len(l.split()) == 3)
total = sum(count.values()) + sum(other.values())
def shorten(name): return re.sub(r'<.*?>|::h[0-9a-f]{16}', '', name)[:110]
inner = collections.Counter(); outer = collections.Counter(); anywhere = collections.Counter()
for place, stack in zip(places, stacks):
    n = count[place]; inner[shorten(stack[0])] += n; outer[shorten(stack[-1])] += n
    for f in {s.split(' @')[0] for s in stack}: anywhere[shorten(f)] += n
for (o, f), n in other.items(): inner['[' + f + ']'] += n; outer['[' + f + ']'] += n
print('samples', total)
for title, c in [('real function', outer), ('anywhere in the inlined functions', anywhere)] + ([('innermost', inner)] if len(sys.argv) > 3 else []):
    print('==', title)
    for name, n in c.most_common(32): print(f'{100*n/total:5.1f}% {name}')
