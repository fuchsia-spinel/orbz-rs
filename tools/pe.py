"""Minimal PE32 helper (no third-party deps) used by the reverse engineering scripts."""
import struct

class PE:
    def __init__(self, path):
        self.data = open(path, 'rb').read()
        d = self.data
        pe = struct.unpack_from('<I', d, 0x3c)[0]
        assert d[pe:pe+4] == b'PE\0\0'
        nsec = struct.unpack_from('<H', d, pe+6)[0]
        optsz = struct.unpack_from('<H', d, pe+20)[0]
        opt = pe + 24
        self.entry = struct.unpack_from('<I', d, opt+16)[0]
        self.base = struct.unpack_from('<I', d, opt+28)[0]
        self.sections = []
        so = opt + optsz
        for i in range(nsec):
            name, vsize, va, rsize, rptr = struct.unpack_from('<8sIIII', d, so + 40*i)
            self.sections.append((name.rstrip(b'\0').decode(), self.base+va, max(vsize, 0), rptr, rsize))
        self.by_name = {s[0]: s for s in self.sections}

    def va2fo(self, va):
        for name, v, vs, rp, rs in self.sections:
            if v <= va < v + max(vs, rs):
                fo = rp + va - v
                if va - v < rs:
                    return fo
        return None

    def fo2va(self, fo):
        for name, v, vs, rp, rs in self.sections:
            if rp <= fo < rp + rs:
                return v + fo - rp
        return None

    def u32(self, va):
        fo = self.va2fo(va)
        return None if fo is None else struct.unpack_from('<I', self.data, fo)[0]

    def cstr(self, va, maxlen=256):
        fo = self.va2fo(va)
        if fo is None:
            return None
        e = self.data.find(b'\0', fo, fo+maxlen)
        if e < 0:
            return None
        return self.data[fo:e].decode('latin1')

    def in_text(self, va):
        n, v, vs, rp, rs = self.by_name['.text']
        return v <= va < v + vs

    def section_bytes(self, name):
        n, v, vs, rp, rs = self.by_name[name]
        return v, self.data[rp:rp+rs]
