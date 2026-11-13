#!/usr/bin/env python3
"""Name constructors / initPersistFields / consoleInit for every ConcreteClassRep<T>.
Usage: classnames.py orbz.exe rtti.json symbols.json out_symbols.txt"""
import sys, json, subprocess, re
sys.path.insert(0, __file__.rsplit('/', 1)[0])
from pe import PE
pe = PE(sys.argv[1])
rtti = json.load(open(sys.argv[2])); sm = json.load(open(sys.argv[3]))
thunks = {int(k, 16): int(v, 16) for k, v in sm['thunks'].items()}
starts = sm['starts']
import bisect
def fn_end(a):
    i = bisect.bisect_right(starts, a)
    return starts[i] if i < len(starts) else a + 0x100
def calls_in(a):
    out = subprocess.run(['objdump', '-d', '-M', 'intel', '--no-show-raw-insn', '--start-address=%#x' % a, '--stop-address=%#x' % fn_end(a), sys.argv[1]], capture_output=True, text=True).stdout
    res = []
    for m in re.finditer(r'\t(call|jmp)\s+0x([0-9a-f]+)', out):
        t = int(m.group(2), 16)
        res.append((m.group(1), thunks.get(t, t)))
    return res
names = {}
for cls, info in rtti.items():
    m = re.match(r'ConcreteClassRep<(\w+)>', cls)
    if not m or not info['vtables']:
        continue
    T = m.group(1)
    slots = [int(s, 16) for s in info['vtables'][0]['slots']]
    slots = [thunks.get(s, s) for s in slots]
    if len(slots) < 3:
        continue
    c1 = calls_in(slots[1])          # create(): alloc ... ctor
    ctor = [t for k, t in c1 if k == 'jmp' or True][-1:] 
    if ctor:
        names[ctor[0]] = T + '__ctor'
    c2 = [t for k, t in calls_in(slots[2])]
    if len(c2) >= 2:
        names[c2[-2]] = T + '__initPersistFields'
        names[c2[-1]] = T + '__consoleInit'
open(sys.argv[4], 'w').write(''.join('%x %s\n' % (a, n) for a, n in sorted(names.items())))
print(len(names), 'names', file=sys.stderr)
