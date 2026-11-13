import sys, struct, re
data = open(sys.argv[1],'rb').read()
needle = sys.argv[2].encode()+b'\0'
base=0x400000
secs=[(0x1000,0x401000,0x27f88d),(0x281000,0x681000,0x20114),(0x2a2000,0x6a2000,0x41000)]
def fo2va(fo):
    for f,v,s in secs:
        if f<=fo<f+s: return v+fo-f
for m in re.finditer(re.escape(needle), data):
    fo=m.start()
    # require string start (preceded by NUL)
    if fo>0 and data[fo-1]!=0: continue
    va=fo2va(fo)
    print("string at VA %08x"%va)
    pat=struct.pack('<I',va)
    for m2 in re.finditer(re.escape(pat), data):
        print("  ref at file %08x VA %08x"%(m2.start(), fo2va(m2.start()) or 0))
