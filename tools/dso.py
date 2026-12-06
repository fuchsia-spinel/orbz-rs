#!/usr/bin/env python3
"""Disassemble a TorqueScript .dso (version 33). Usage: dso.py file.dso [--raw]"""
import struct, sys

OPS = """FUNC_DECL CREATE_OBJECT CREATE_DATABLOCK NAME_OBJECT ADD_OBJECT END_OBJECT JMPIFFNOT JMPIFNOT JMPIFF JMPIF JMPIFNOT_NP JMPIF_NP JMP RETURN
CMPEQ CMPGR CMPGE CMPLT CMPLE CMPNE XOR MOD BITAND BITOR NOT NOTF ONESCOMPLEMENT SHR SHL AND OR ADD SUB MUL DIV NEG
SETCURVAR SETCURVAR_CREATE SETCURVAR_ARRAY SETCURVAR_ARRAY_CREATE LOADVAR_UINT LOADVAR_FLT LOADVAR_STR SAVEVAR_UINT SAVEVAR_FLT SAVEVAR_STR
SETCUROBJECT SETCUROBJECT_NEW SETCURFIELD SETCURFIELD_ARRAY LOADFIELD_UINT LOADFIELD_FLT LOADFIELD_STR SAVEFIELD_UINT SAVEFIELD_FLT SAVEFIELD_STR
STR_TO_UINT STR_TO_FLT STR_TO_NONE FLT_TO_UINT FLT_TO_STR FLT_TO_NONE UINT_TO_FLT UINT_TO_STR UINT_TO_NONE
LOADIMMED_UINT LOADIMMED_FLT TAG_TO_STR LOADIMMED_STR LOADIMMED_IDENT CALLFUNC_RESOLVE CALLFUNC NOP72
ADVANCE_STR ADVANCE_STR_APPENDCHAR ADVANCE_STR_COMMA ADVANCE_STR_NUL REWIND_STR TERMINATE_REWIND_STR COMPARE_STR PUSH PUSH_FRAME BREAK""".split()
OPN = {n: i for i, n in enumerate(OPS)}

def load(path):
    d = open(path, 'rb').read()
    p = 0
    def u32():
        nonlocal p
        v = struct.unpack_from('<I', d, p)[0]; p += 4; return v
    ver = u32()
    n = u32(); gstr = d[p:p+n]; p += n
    n = u32(); gflt = [struct.unpack_from('<d', d, p+8*i)[0] for i in range(n)]; p += 8*n
    n = u32(); fstr = d[p:p+n]; p += n
    n = u32(); fflt = [struct.unpack_from('<d', d, p+8*i)[0] for i in range(n)]; p += 8*n
    code_size = u32(); lbp = u32()
    code = []
    for _ in range(code_size):
        b = d[p]; p += 1
        if b == 0xFF:
            code.append(u32())
        else:
            code.append(b)
    lines = [(u32(), u32()) for _ in range(lbp)]
    idents = {}
    cnt = u32()
    for _ in range(cnt):
        off = u32(); c = u32()
        for _ in range(c):
            idents[u32()] = off
    for ip_, off_ in idents.items():
        code[ip_] = off_
    return dict(ver=ver, gstr=gstr, fstr=fstr, gflt=gflt, fflt=fflt, code=code, lines=lines, idents=idents, rest=len(d)-p)

def cstr(tab, off):
    e = tab.find(b'\0', off)
    return tab[off:e].decode('latin1')

def disasm(m, ops=OPS):
    code = m['code']; ids = m['idents']
    out = []  # (ip, name, operands, text)
    ip = 0
    infn = []  # stack of end ips
    def tab():
        return m['fstr'] if infn else m['gstr']
    def ftab():
        return m['fflt'] if infn else m['gflt']
    def ident(i):
        if i not in ids:
            return ''
        return cstr(m['gstr'], code[i])
    while ip < len(code):
        while infn and ip >= infn[-1]:
            infn.pop()
        op = ops[code[ip]] if code[ip] < len(ops) else 'OP%d' % code[ip]
        start = ip; ip += 1
        arg = ''
        if op == 'FUNC_DECL':
            nm = cstr(m['gstr'], code[ip]) if False else None
            # names in the decl use the global table? use the table in force at the decl (outer)
            name = ident(ip); ns = ident(ip+1); pkg = ident(ip+2)
            has = code[ip+3]; end = code[ip+4]; argc = code[ip+5]
            args = [ident(ip+6+i) for i in range(argc)]
            ip += 6 + argc
            arg = '%s::%s pkg=%s body=%d end=%d args=%s' % (ns, name, pkg, has, end, args)
            if has: infn.append(end)
        elif op == 'CREATE_OBJECT':
            arg = 'parent=%s isDB=%d fail=%d' % (ident(ip), code[ip+1], code[ip+2]); ip += 3
        elif op in ('ADD_OBJECT', 'END_OBJECT'):
            arg = 'root=%d' % code[ip]; ip += 1
        elif op.startswith('JMP'):
            arg = 'L%d' % code[ip]; ip += 1
        elif op in ('SETCURVAR', 'SETCURVAR_CREATE', 'SETCURFIELD', 'LOADIMMED_IDENT'):
            arg = ident(ip); ip += 1
        elif op == 'LOADIMMED_UINT':
            arg = str(code[ip]); ip += 1
        elif op == 'LOADIMMED_FLT':
            arg = repr(ftab()[code[ip]]); ip += 1
        elif op in ('TAG_TO_STR', 'LOADIMMED_STR'):
            arg = repr(cstr(tab(), code[ip])); ip += 1
        elif op in ('CALLFUNC_RESOLVE', 'CALLFUNC'):
            arg = '%s ns=%s type=%d' % (ident(ip), ident(ip+1), code[ip+2]); ip += 3
        elif op == 'ADVANCE_STR_APPENDCHAR':
            arg = repr(chr(code[ip])); ip += 1
        out.append((start, op, arg, bool(infn)))
    return out

if __name__ == '__main__':
    m = load(sys.argv[1])
    print('version', m['ver'], 'code', len(m['code']), 'lines', len(m['lines']), 'trailing', m['rest'])
    for ip, op, arg, inf in disasm(m):
        print('%5d %s %s' % (ip, op, arg))
