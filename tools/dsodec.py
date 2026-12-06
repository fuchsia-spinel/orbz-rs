#!/usr/bin/env python3
"""Pseudo-decompile a TorqueScript .dso (v33) to readable source with gotos. Usage: dsodec.py file.dso"""
import sys
sys.path.insert(0, '/home/claude/w/tools')
import dso

BIN = dict(CMPEQ='==', CMPGR='>', CMPGE='>=', CMPLT='<', CMPLE='<=', CMPNE='!=', XOR='^', MOD='%', BITAND='&', BITOR='|',
           SHR='>>', SHL='<<', AND='&&', OR='||', ADD='+', SUB='-', MUL='*', DIV='/', COMPARE_STR='$=')

def q(s):
    return '"' + s.replace('\\', '\\\\').replace('"', '\\"').replace('\n', '\\n').replace('\t', '\\t').replace('\r', '\\r') + '"'

def run(path):
    m = dso.load(path)
    ins = dso.disasm(m)
    code = m['code']
    # jump targets
    targets = set()
    for ip, op, arg, inf in ins:
        if op.startswith('JMP'):
            targets.add(int(arg[1:]))
    out = []
    ind = [0]
    def emit(s):
        out.append('    ' * ind[0] + s)
    st = []            # expression stack
    frames = []        # call arg frames
    concat = []        # string concat frames: (pieces, nextsep)
    curvar = curfield = curobj = None
    fn_end = []
    obj_stack = []
    for n, (ip, op, arg, inf) in enumerate(ins):
        while fn_end and ip >= fn_end[-1]:
            fn_end.pop(); ind[0] -= 1; emit('}')
        if ip in targets:
            out.append('    ' * max(ind[0] - 1, 0) + 'L%d:' % ip)
        def pop():
            return st.pop() if st else '<?>'
        if op == 'FUNC_DECL':
            nm, rest = arg.split(' pkg=', 1)
            args = rest[rest.index('args=') + 5:]
            pkg = rest.split(' body=')[0]
            end = int(rest.split(' end=')[1].split()[0])
            nm = nm.lstrip(':')
            emit('function %s%s%s' % (nm, args.replace("'", '').replace('[', '(').replace(']', ')'), '   // package=' + pkg if pkg else ''))
            emit('{'); ind[0] += 1
            fn_end.append(end)
        elif op == 'LOADIMMED_UINT': st.append(arg)
        elif op == 'LOADIMMED_FLT': st.append(arg)
        elif op in ('LOADIMMED_STR',): st.append(q(eval(arg)))
        elif op == 'TAG_TO_STR': st.append("'" + eval(arg) + "'")
        elif op == 'LOADIMMED_IDENT': st.append(arg)
        elif op in ('SETCURVAR', 'SETCURVAR_CREATE'): curvar = arg
        elif op in ('SETCURVAR_ARRAY', 'SETCURVAR_ARRAY_CREATE'):
            curvar = pop()
        elif op.startswith('LOADVAR'): st.append(curvar)
        elif op.startswith('SAVEVAR'):
            v = pop(); emit('%s = %s;' % (curvar, v)); st.append('(' + curvar + ')')
        elif op == 'SETCUROBJECT': curobj = pop()
        elif op == 'SETCUROBJECT_NEW': curobj = 'NEW'
        elif op == 'SETCURFIELD': curfield = arg
        elif op == 'SETCURFIELD_ARRAY': curfield = '%s[%s]' % (curfield, pop())
        elif op.startswith('LOADFIELD'): st.append('%s.%s' % (curobj, curfield))
        elif op.startswith('SAVEFIELD'):
            v = pop()
            if curobj == 'NEW': emit('%s = %s;' % (curfield, v))
            else: emit('%s.%s = %s;' % (curobj, curfield, v))
            st.append('(assigned)')
        elif op in ('STR_TO_NONE', 'FLT_TO_NONE', 'UINT_TO_NONE'):
            e = pop()
            if e not in ('(assigned)',) and not (e.startswith('(%') or e.startswith('($')):
                emit('%s;' % e)
        elif op.endswith('_TO_UINT') or op.endswith('_TO_FLT') or op.endswith('_TO_STR'):
            pass
        elif op in BIN:
            a = pop(); b = pop(); st.append('(%s %s %s)' % (a, BIN[op], b))
        elif op == 'NOT' or op == 'NOTF': st.append('!%s' % pop())
        elif op == 'NEG': st.append('-%s' % pop())
        elif op == 'ONESCOMPLEMENT': st.append('~%s' % pop())
        elif op == 'PUSH_FRAME': frames.append([])
        elif op == 'PUSH':
            frames[-1].append(pop())
        elif op in ('CALLFUNC', 'CALLFUNC_RESOLVE'):
            name, rest = arg.split(' ns=', 1)
            ns, ty = rest.rsplit(' type=', 1)
            a = frames.pop() if frames else []
            if ty == '1' and a:
                st.append('%s.%s(%s)' % (a[0], name, ', '.join(a[1:])))
            else:
                st.append('%s%s(%s)' % (ns + '::' if ns else '', name, ', '.join(a)))
        elif op == 'ADVANCE_STR':
            concat.append([pop()]); concat[-1].append(' @ ')
        elif op == 'ADVANCE_STR_APPENDCHAR':
            c = eval(arg); concat.append([pop()]); concat[-1].append({' ': ' SPC ', '\t': ' TAB ', '\n': ' NL '}.get(c, ' @ "%s" @ ' % c))
        elif op == 'ADVANCE_STR_COMMA':
            concat.append([pop()]); concat[-1].append(' @ "," @ ')
        elif op == 'ADVANCE_STR_NUL':
            concat.append([pop()]); concat[-1].append(' @ ')
        elif op in ('REWIND_STR', 'TERMINATE_REWIND_STR'):
            last = pop(); c = concat.pop() if concat else ['<?>', ' @ ']
            st.append('(' + c[0] + c[1] + last + ')')
        elif op == 'CREATE_OBJECT':
            a = frames.pop() if frames else []
            parent, isdb, fail = arg.split()
            parent = parent.split('=', 1)[1]
            cls = a[0] if a else '?'; nm = a[1] if len(a) > 1 else ''
            extra = ', '.join(a[2:])
            emit('%s %s(%s)%s%s' % ('datablock' if isdb == 'isDB=1' else 'new', cls, nm + (', ' + extra if extra else ''), (' : ' + parent) if parent else '', ''))
            emit('{'); ind[0] += 1
        elif op == 'ADD_OBJECT':
            emit('// -- children --')
        elif op == 'END_OBJECT':
            ind[0] -= 1; emit('};')
            st.append('(object)')
        elif op == 'JMP': emit('goto %s;' % arg)
        elif op in ('JMPIFNOT', 'JMPIFFNOT'): emit('if (!%s) goto %s;' % (pop(), arg))
        elif op in ('JMPIF', 'JMPIFF'): emit('if (%s) goto %s;' % (pop(), arg))
        elif op in ('JMPIFNOT_NP', 'JMPIF_NP'):
            v = st[-1] if st else '<?>'
            emit('// short-circuit: %s %s -> %s (value kept, else popped)' % ('if !' if op == 'JMPIFNOT_NP' else 'if', v, arg))
            st.pop() if st else None
        elif op == 'RETURN': emit('return %s;' % pop() if st else 'return;')
        elif op == 'BREAK': emit('break;')
        elif op in ('NOP72', 'CREATE_DATABLOCK', 'NAME_OBJECT'): pass
        else: emit('// ?? %s %s' % (op, arg))
    while fn_end:
        fn_end.pop(); ind[0] -= 1; emit('}')
    return '\n'.join(out)

if __name__ == '__main__':
    print(run(sys.argv[1]))
