#!/usr/bin/env python3
"""Recover the C++ class hierarchy and vtables of an MSVC-built PE from RTTI.
Usage: rtti.py orbz.exe out.json"""
import sys, json, struct, re
sys.path.insert(0, __file__.rsplit('/', 1)[0])
from pe import PE

pe = PE(sys.argv[1])
d = pe.data

# 1. type descriptors: '.?AV' / '.?AU' names. Descriptor = vftable(4) spare(4) name
tds = {}   # td_va -> demangled-ish name
for m in re.finditer(rb'\.\?A[VU][A-Za-z0-9_@?$]+@@\x00', d):
    fo = m.start()
    va = pe.fo2va(fo)
    if va is None:
        continue
    raw = m.group(0)[:-1].decode()
    tds[va - 8] = raw

def pretty(raw):
    # .?AVBall@@ -> Ball ; .?AV?$ConcreteClassRep@VBall@@@@ -> ConcreteClassRep<Ball>
    body = raw[4:]
    m = re.match(r'\?\$(\w+)@(.*)@@$', body)
    if m:
        args = re.findall(r'[VU](\w+)@@', m.group(2) + '@@')
        return '%s<%s>' % (m.group(1), ','.join(args))
    return body.split('@')[0]

# 2. COLs: [sig=0][offset][cdOffset][pTypeDescriptor][pCHD] in .rdata
rdv, rd = pe.section_bytes('.rdata')
dv, dd = pe.section_bytes('.data')
cols = {}  # col_va -> (td_va, chd_va, offset)
td_set = set(tds)
for sec_va, sec in ((rdv, rd), (dv, dd)):
    for i in range(0, len(sec) - 20, 4):
        sig, off, cdoff, ptd, pchd = struct.unpack_from('<IIIII', sec, i)
        if sig == 0 and ptd in td_set and off < 0x1000 and pe.va2fo(pchd) is not None:
            cols[sec_va + i] = (ptd, pchd, off)

# 3. vtables: dword equal to a COL VA, followed by function pointers
vtables = {}  # class -> list of dicts
col_set = set(cols)
for sec_va, sec in ((rdv, rd), (dv, dd)):
    for i in range(0, len(sec) - 4, 4):
        v = struct.unpack_from('<I', sec, i)[0]
        if v in col_set:
            vt = sec_va + i + 4
            slots = []
            j = 0
            while True:
                p = pe.u32(vt + 4*j)
                if p is None or not pe.in_text(p) or (vt + 4*j) in col_set:
                    break
                slots.append(p)
                j += 1
                if j > 400:
                    break
            ptd, pchd, off = cols[v]
            vtables.setdefault(pretty(tds[ptd]), []).append(dict(vtable=vt, offset=off, slots=slots, chd=pchd))

# 4. class hierarchy descriptors
def bases(chd):
    sig, attr, n, arr = struct.unpack_from('<IIII', d, pe.va2fo(chd))
    out = []
    for k in range(n):
        bcd = pe.u32(arr + 4*k)
        td, ncont, mdisp, pdisp, vdisp, battr, pchd = struct.unpack_from('<IIiiiII', d, pe.va2fo(bcd))
        out.append(dict(name=pretty(tds[td]) if td in tds else hex(td), contained=ncont, mdisp=mdisp))
    return out

classes = {}
for cname, vts in vtables.items():
    v0 = vts[0]
    b = bases(v0['chd'])
    classes[cname] = dict(
        vtables=[dict(addr=hex(v['vtable']), offset=v['offset'], slots=[hex(s) for s in v['slots']]) for v in vts],
        hierarchy=[x['name'] for x in b],   # self first, then all bases (MSVC order)
    )
# classes with RTTI but no vtable found
for td, raw in tds.items():
    n = pretty(raw)
    if n not in classes:
        classes[n] = dict(vtables=[], hierarchy=[])
json.dump(classes, open(sys.argv[2], 'w'), indent=1, sort_keys=True)
print(len(tds), 'type descriptors,', len(cols), 'COLs,', len(vtables), 'classes with vtables', file=sys.stderr)
