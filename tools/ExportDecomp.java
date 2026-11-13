//@category Orbz
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.address.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import java.io.*;
import java.util.*;

public class ExportDecomp extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] args = getScriptArgs();
        String symFile = args[0];
        String outFile = args[1];
        int applied = 0;
        try (BufferedReader br = new BufferedReader(new FileReader(symFile))) {
            String line;
            while ((line = br.readLine()) != null) {
                String[] p = line.trim().split(" ");
                if (p.length != 2) continue;
                Address a = toAddr(Long.parseLong(p[0], 16));
                try {
                    Function f = getFunctionAt(a);
                    if (f == null) f = createFunction(a, p[1]);
                    if (f != null) { f.setName(p[1], SourceType.USER_DEFINED); applied++; }
                } catch (Exception e) { /* ignore */ }
            }
        }
        println("applied names: " + applied);
        DecompInterface di = new DecompInterface();
        di.openProgram(currentProgram);
        int n = 0, fail = 0;
        try (PrintWriter out = new PrintWriter(new BufferedWriter(new FileWriter(outFile)))) {
            FunctionIterator it = currentProgram.getFunctionManager().getFunctions(true);
            while (it.hasNext()) {
                Function f = it.next();
                if (f.isThunk()) {
                    out.println("// THUNK " + f.getEntryPoint() + " " + f.getName() + " -> " + (f.getThunkedFunction(true) != null ? f.getThunkedFunction(true).getEntryPoint() : "?"));
                    continue;
                }
                DecompileResults r = di.decompileFunction(f, 40, monitor);
                out.println("// ==== FUNC " + f.getEntryPoint() + " " + f.getName() + " size=" + f.getBody().getNumAddresses());
                if (r != null && r.decompileCompleted() && r.getDecompiledFunction() != null) {
                    out.println(r.getDecompiledFunction().getC());
                    n++;
                } else {
                    out.println("// decompile failed");
                    fail++;
                }
            }
        }
        println("decompiled " + n + " failed " + fail);
    }
}
