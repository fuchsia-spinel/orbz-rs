import sys, struct, json
from collections import Counter, defaultdict
d=open(sys.argv[1],'rb').read()
SECS=[(0x1000,0x401000,0x27f88d),(0x281000,0x681000,0x20114),(0x2a2000,0x6a2000,0x41000)]
def va2fo(va):
    for f,v,s in SECS:
        if v<=va<v+s: return f+va-v
def printable(s): return all(32<=ord(c)<127 or c in '\n\t' for c in s)
def cstr(va):
    fo=va2fo(va)
    if fo is None or va<0x681000: return None
    e=d.index(b'\0',fo); s=d[fo:e].decode('latin1')
    return s if printable(s) else None
TEXT_FO,TEXT_VA,TEXT_SZ=SECS[0]
def parse_pushes(p, maxn=8):
    out=[]
    for _ in range(maxn):
        if p-5 >= 0 and d[p-5]==0x68 and struct.unpack('<I',d[p-4:p])[0] >= 0x400000:
            out.append(struct.unpack('<I',d[p-4:p])[0]); p-=5
        elif d[p-2]==0x6a: out.append(d[p-1]); p-=2
        elif d[p-5]==0x68: out.append(struct.unpack('<I',d[p-4:p])[0]); p-=5
        else: break
    return out
sites=defaultdict(list)
i=TEXT_FO; end=TEXT_FO+TEXT_SZ
while True:
    i=d.find(b'\xb9',i,end)
    if i<0: break
    if d[i+5]==0xe8:
        rel=struct.unpack('<i',d[i+6:i+10])[0]
        tgt=TEXT_VA+(i+10-TEXT_FO)+rel
        pushes=parse_pushes(i)
        sites[tgt].append((i,pushes,struct.unpack('<I',d[i+1:i+5])[0]))
    i+=1
# keep targets whose pushes include a string name in .data/.rdata and a code pointer
out=[]
for tgt,lst in sites.items():
    cnt=0
    for i,p,inst in lst:
        if len(p)>=4 and any(isinstance(x,int) and 0x401000<=x<0x681000 for x in p):
            cnt+=1
    if cnt>=5: print(hex(tgt),len(lst),cnt,file=sys.stderr)
res=[]
for tgt,lst in sites.items():
    ok=[(i,p,inst) for i,p,inst in lst if len(p)>=5 and 0x401000<=p[2]<0x681000 and cstr(p[1]) is not None and len(cstr(p[1]))>0]
    print(hex(tgt),len(lst),len(ok),file=sys.stderr)
    if len(ok)<5: continue
    for i,p,inst in ok:
        # layout from earlier: pushes reversed order: max, min, usage, cb, name, [class]
        # ConsoleConstructor(className,name,cb,usage,minArgs,maxArgs): pushed right-to-left => backwards list = [max,min,usage,cb,name,class]
        cls,name,cb,usage,mn,mx=(p+[0]*6)[:6]
        res.append(dict(target=hex(tgt),cls=cstr(cls) if cls>0xff else None,name=cstr(name),usage=cstr(usage) if usage>0xff else None,cb=hex(cb),min=mn,max=mx,site=hex(TEXT_VA+i-TEXT_FO)))
json.dump(res,open(sys.argv[2],'w'),indent=1)
print(len(res),"registrations",Counter(r['target'] for r in res),file=sys.stderr)
