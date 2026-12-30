"""Trial only. Divides samples of icount -s among parts of the simulator. The first
rule counts that matches any function of the call chain, from the innermost outwards.
  parts.py SAMPLES BINARY RULES(reference|fast)"""
import collections, re, subprocess, sys
samples, binary, which = sys.argv[1:4]
name = binary.split('/')[-1]
chains = collections.Counter(line.strip() for line in open(samples))
segments = [tuple(int(x, 16) for x in m.groups()) for m in re.finditer(r'LOAD\s+(0x\w+) (0x\w+) 0x\w+ (0x\w+)', subprocess.run(['readelf', '-lW', binary], capture_output=True, text=True).stdout)]
def address(o):
    return next((o - a + v for a, v, n in segments if a <= o < a + n), 0)
wanted = {}
for chain in chains:
    for place in filter(None, chain.split(';')):
        offset, file = place.split(' ', 1)
        if file.endswith(name): wanted[place] = address(int(offset, 16))
order = list(wanted)
text = subprocess.run(['llvm-addr2line', '-a', '-i', '-f', '-C', '-e', binary], input='\n'.join(hex(wanted[p]) for p in order), capture_output=True, text=True).stdout
stacks = []
for line in text.splitlines():
    if re.fullmatch('0x[0-9a-f]+', line): now = []; stacks.append(now); is_name = True
    elif is_name: now.append(line); is_name = False
    else: now[-1] += ' @' + '/'.join(line.split('/')[-2:]); is_name = True
frames = dict(zip(order, stacks))
rules = {
 'reference': [
  ('start: checking the machine, ELF, random stack', r'Program::load|Runner::new|State::new|sim::load|validate|isa_\w+::machine'),
  ('decode and prepare each encoding once', r'Runner::decode|PreparedInstruction::for_machine|PreparedInstruction::new'),
  ('lookup: hash and compare the bytes', r'hash_one|HashMap|contains_key|hashbrown'),
  ('fetch: read the bytes of the instruction', r'Runner::fetch|drop_in_place.*Fetched'),
  ('allocation: buffers for writes', r'__rdl_alloc|__rust_alloc|__rdl_dealloc|__rust_dealloc|raw_vec|drop_in_place'),
  ('memory of loads and stores', r'read_byte|check_access|check_store|write_byte|device_at'),
  ('registers', r'read_register|register_width|write_register'),
  ('cycles', None),
  ('expressions', r'evaluator::eval\b|BitWord'),
  ('effects: loop, checks for conflicts', r'writes_from|PcConvention::writes'),
  ('commit and next address', r'commit|Runner.*::step'),
  ('interrupts', r'Interrupts'),
  ('checks after each instruction', r'Program::steps'),
 ],
 'fast': [
  ('start', r'Program::load|Runner::new|State::new|sim::load|validate|isa_\w+::machine|Fast::new'),
  ('translation', r'translate|for_machine|trial::parts|decode|Translator'),
  ('lookup by address', r'Fast::ready'),
  ('memory', r'Fast::load|check_store|commit_stores|State::load'),
  ('steps', r'Fast::steps|calculate'),
  ('delay slots and next address', r'step_ready|Fast::step'),
  ('interrupts', r'Interrupts'),
  ('loop and checks', r'run_trial'),
 ]}[which]
parts = collections.Counter(); missed = collections.Counter()
for chain, n in chains.items():
    flat = []
    for place in filter(None, chain.split(';')):
        flat += frames.get(place) or ['libc']
    is_malloc = flat and flat[0] == 'libc'
    whole = '\n'.join(flat)
    for part, pattern in rules:
        if pattern and re.search(pattern, whole): parts[part] += n; break
    else: parts['other'] += n; missed[whole[:300]] += n
total = sum(chains.values()); start = sum(n for p, n in parts.items() if p.startswith('start'))
print(f'{total} samples, {100*start/total:.1f}% of them for the start. Of the rest:')
for part, n in parts.most_common():
    if not part.startswith('start'): print(f'  {100*n/(total-start):5.1f}% {part}')
for w, n in missed.most_common(3): print('   ?', n, w.replace('\n', ' < ')[:250])
