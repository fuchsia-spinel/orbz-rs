#!/usr/bin/env python3
"""Annotated disassembly of one function in orbz.exe.
Usage: dis.py orbz.exe symbols.json <addr|symbol-substring> [maxbytes]"""
import sys, json, re, subprocess, bisect
sys.path.insert(0, __file__.rsplit('/', 1)[0])
from pe import PE
pe = PE(sys.argv[1])
sm = json.load(open(sys.argv[2]))
starts = sm['starts']; syms = {int(k, 16): v for k, v in sm['syms'].items()}
thunks = {int(k, 16): int(v, 16) for k, v in sm.get('thunks', {}).items()}
arg = sys.argv[3]
if re.fullmatch(r'(0x)?[0-9a-fA-F]+', arg) and len(arg.replace('0x', '')) >= 5:
    addr = int(arg, 16)
    addr = thunks.get(addr, addr)
else:
    hits = [a for a, n in syms.items() if arg.lower() in n.lower()]
    if not hits:
        sys.exit('no symbol matching ' + arg)
    if len(hits) > 1:
        for a in sorted(hits): print(hex(a), syms[a])
        sys.exit()
    addr = hits[0]
i = bisect.bisect_right(starts, addr) - 1
start = starts[i]
end = starts[i + 1] if i + 1 < len(starts) else start + 0x400
if len(sys.argv) > 4:
    end = min(end, start + int(sys.argv[4], 0))
out = subprocess.run(['objdump', '-d', '-M', 'intel', '--no-show-raw-insn', '--start-address=%#x' % start, '--stop-address=%#x' % end, sys.argv[1]], capture_output=True, text=True).stdout
print('; %s  %#x..%#x (%d bytes)' % (syms.get(start, '?'), start, end, end - start))
def ann(m):
    v = int(m.group(0), 16)
    if v in thunks:
        r = thunks[v]
        return '%s->%#x%s' % (m.group(0), r, (' <%s>' % syms[r]) if r in syms else '')
    if v in syms: return m.group(0) + ' <%s>' % syms[v]
    if pe.base + 0x280000 <= v < pe.base + 0x520000:
        s = pe.cstr(v, 120)
        if s and len(s) >= 3 and all(32 <= ord(c) < 127 or c in '\n\t' for c in s):
            return m.group(0) + ' "%s"' % s.replace('\n', '\\n')
    return m.group(0)
for line in out.splitlines():
    if re.match(r'\s+[0-9a-f]+:', line):
        line = re.sub(r'0x[0-9a-f]{6,8}\b', ann, line)
        print(line)
