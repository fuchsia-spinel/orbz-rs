#!/usr/bin/env python3
"""Scan orbz.exe for console registrations (Con::addCommand / addVariable overloads,
static ConsoleConstructor objects). Usage: conscan.py orbz.exe symbols.json out.json"""
import sys, json, struct
from collections import defaultdict, Counter
sys.path.insert(0, __file__.rsplit('/', 1)[0])
from pe import PE
pe = PE(sys.argv[1]); d = pe.data
sm = json.load(open(sys.argv[2]))
thunks = {int(k, 16): int(v, 16) for k, v in sm['thunks'].items()}
tn, tva, tvs, trp, trs = pe.by_name['.text']

def printable(s):
    return s is not None and len(s) > 0 and all(32 <= ord(c) < 127 or c in '\n\t' for c in s)
def cstr(va):
    if va < pe.base + 0x280000 or va > pe.base + 0x520000:
        return None
    s = pe.cstr(va, 300)
    return s if printable(s) else None
def resolve(a):
    return thunks.get(a, a)

def pushes_before(fo, maxn=8):
    """Walk backwards over consecutive push imm instructions ending at file offset fo."""
    out = []; p = fo
    for _ in range(maxn):
        if p - 5 >= trp and d[p-5] == 0x68 and struct.unpack_from('<I', d, p-4)[0] >= 0x400000:
            out.append(struct.unpack_from('<I', d, p-4)[0]); p -= 5
        elif p - 2 >= trp and d[p-2] == 0x6a:
            out.append(d[p-1]); p -= 2
        elif p - 5 >= trp and d[p-5] == 0x68:
            out.append(struct.unpack_from('<I', d, p-4)[0]); p -= 5
        else:
            break
    return out   # nearest push first

calls = defaultdict(list)   # resolved target -> [(site_va, pushes)]
for fo in range(trp, trp + trs - 5):
    kind = d[fo]
    if kind == 0xe8:
        rel = struct.unpack_from('<i', d, fo + 1)[0]
        site = pe.fo2va(fo)
        tgt = resolve((site + 5 + rel) & 0xffffffff)
        p = pushes_before(fo)
        if p:
            calls[tgt].append((site, p))
    elif kind == 0xb9 and d[fo+5] == 0xe8:   # static ConsoleConstructor: mov ecx, obj ; call ctor
        rel = struct.unpack_from('<i', d, fo + 6)[0]
        site = pe.fo2va(fo + 5)
        tgt = resolve((site + 5 + rel) & 0xffffffff)
        p = pushes_before(fo)
        if p:
            calls[tgt].append((site, p))

commands = []
variables = []
for tgt, lst in calls.items():
    # command registration: nearest-first = [class, name, cb, usage, min, max]
    cm = []
    for site, p in lst:
        if len(p) >= 6:
            cls, name, cb, usage, mn, mx = p[:6]
            if (cls == 0 or cstr(cls)) and cstr(name) and pe.in_text(cb) and (usage == 0 or cstr(usage)) and mn < 0x100 and mx < 0x100:
                cm.append(dict(target=hex(tgt), cls=cstr(cls) if cls else None, name=cstr(name), cb=hex(resolve(cb)),
                               usage=cstr(usage) if usage else None, min=mn, max=mx, site=hex(site)))
    if len(cm) >= 5:
        commands += cm
    # variable registration: nearest-first = [name, type, addr]
    vm = []
    for site, p in lst:
        if len(p) >= 3:
            name, typ, addr = p[:3]
            if cstr(name) and typ < 0x40 and addr >= pe.base + 0x2a2000 and addr < pe.base + 0x520000:
                vm.append(dict(target=hex(tgt), name=cstr(name), type=typ, addr=hex(addr), site=hex(site)))
    if len(vm) >= 5:
        variables += vm
json.dump(dict(commands=commands, variables=variables), open(sys.argv[3], 'w'), indent=1)
print(len(commands), 'commands,', len(variables), 'variables;', 'targets:',
      Counter(c['target'] for c in commands).most_common(8), file=sys.stderr)
