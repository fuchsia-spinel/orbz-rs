#!/usr/bin/env python3
"""Print decompiled functions from re/decomp_all.c.
  fn.py <name-substring|0xaddr> [...]   print matching functions
  fn.py -l <substring>                  list matches (addr, name, size)"""
import sys, re, os
path = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 're', 'decomp_all.c')
text = open(path, encoding='latin1').read()
parts = re.split(r'(?m)^// ==== FUNC ', text)[1:]
funcs = []
for p in parts:
    head, _, body = p.partition('\n')
    m = re.match(r'(\w+) (\S+) size=(\d+)', head)
    funcs.append((m.group(1).lstrip('0') or '0', m.group(2), int(m.group(3)), head, body))
args = sys.argv[1:]
listing = False
if args and args[0] == '-l':
    listing = True
    args = args[1:]
for a in args:
    for addr, name, size, head, body in funcs:
        if a.lower().startswith('0x'):
            ok = addr == a[2:].lower().lstrip('0')
        else:
            ok = a.lower() in name.lower()
        if ok:
            if listing:
                print('%s %s %d' % (addr, name, size))
            else:
                print('// ==== %s' % head)
                print(body)
