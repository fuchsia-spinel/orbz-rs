#!/usr/bin/env python3
"""Build a symbol/function map for orbz.exe from RTTI + console registrations.
Usage: symbols.py orbz.exe rtti.json conreg.json out.json"""
import sys, json, re, struct
sys.path.insert(0, __file__.rsplit('/', 1)[0])
from pe import PE

pe = PE(sys.argv[1])
rtti = json.load(open(sys.argv[2]))
conreg = json.load(open(sys.argv[3]))
d = pe.data
tn, tva, tvs, trp, trs = pe.by_name['.text']

# function starts: preceded by int3 padding, and not itself padding
def resolve(a):
    """Follow incremental-link jump thunks (E9 rel32) to the real function body."""
    for _ in range(4):
        fo = pe.va2fo(a)
        if fo is None or d[fo] != 0xe9:
            break
        a = (a + 5 + struct.unpack_from('<i', d, fo + 1)[0]) & 0xffffffff
    return a

def terminator_before(j):
    """True if the bytes ending at offset j (exclusive) look like a function-ending instruction."""
    if d[j-1] == 0xc3:
        return True
    if j >= 3 and d[j-3] == 0xc2:
        return True
    if j >= 5 and d[j-5] == 0xe9:
        return True
    if j >= 2 and d[j-2] == 0xeb:
        return True
    if j >= 6 and d[j-6] == 0xff and d[j-5] == 0x25:
        return True
    return False

starts = set()
fo = trp + 1
end = trp + trs
while fo < end:
    if d[fo] in (0xcc, 0x90):
        j = fo
        while fo < end and d[fo] in (0xcc, 0x90):
            fo += 1
        if fo < end and terminator_before(j):
            starts.add(pe.fo2va(fo))
    else:
        fo += 1
starts.add(pe.base + 0x1000)

syms = {}
def name(addr, n, prio):
    if addr not in syms or syms[addr][1] < prio:
        syms[addr] = (n, prio)

for r in conreg:
    cb = resolve(int(r['cb'], 16))
    n = ('%s::%s' % (r['cls'], r['name'])) if r['cls'] else r['name']
    name(cb, 'con:' + n, 5)
    starts.add(cb)

# vtable slot names (derived slots keep the base-class name)
vt_first = {}
for cls, info in rtti.items():
    for vt in info['vtables']:
        if vt['offset'] == 0:
            vt_first.setdefault(cls, [resolve(int(s, 16)) for s in vt['slots']])
for cls, slots in vt_first.items():
    hier = rtti[cls]['hierarchy'][1:] if rtti[cls]['hierarchy'] else []
    for i, ra in enumerate(slots):
        a = ra
        owner = cls
        for b in reversed(hier):          # most distant base first
            bs = vt_first.get(b)
            if bs and i < len(bs) and bs[i] == a:
                owner = b
                break
        name(ra, '%s::vf%d' % (owner, i), 3 if owner == cls else 2)
        starts.add(ra)

thunks = {}
for fo in range(trp, trp + 0x20000):
    if d[fo] == 0xe9:
        a = pe.fo2va(fo)
        r = resolve(a)
        if r != a and pe.in_text(r):
            thunks[hex(a)] = hex(r)
out = dict(starts=sorted(starts), syms={hex(a): v[0] for a, v in syms.items()}, thunks=thunks)
json.dump(out, open(sys.argv[4], 'w'))
print(len(starts), 'function starts,', len(syms), 'named', file=sys.stderr)
