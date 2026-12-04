// Decompile functions that (transitively, 3 levels) call HidD_SetFeature/GetFeature.
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import java.io.*;
import java.util.*;

public class DumpHid extends GhidraScript {
    public void run() throws Exception {
        String out = getScriptArgs().length > 0 ? getScriptArgs()[0] : "hid_decomp.c";
        Set<Function> seen = new LinkedHashSet<>();
        Deque<Function> work = new ArrayDeque<>();
        int[] depth = {0};
        Map<Function,Integer> lvl = new HashMap<>();
        for (Symbol s : currentProgram.getSymbolTable().getAllSymbols(true)) {
            String n = s.getName();
            if (!(n.equals("HidD_SetFeature") || n.equals("HidD_GetFeature"))) continue;
            for (Reference r : getReferencesTo(s.getAddress())) {
                Function f = getFunctionContaining(r.getFromAddress());
                if (f != null && seen.add(f)) { work.add(f); lvl.put(f, 0); }
            }
        }
        while (!work.isEmpty()) {
            Function f = work.poll();
            int l = lvl.get(f);
            if (l >= 3) continue;
            for (Function c : f.getCallingFunctions(monitor)) {
                if (seen.add(c)) { work.add(c); lvl.put(c, l + 1); }
            }
        }
        DecompInterface di = new DecompInterface();
        di.openProgram(currentProgram);
        try (PrintWriter pw = new PrintWriter(new FileWriter(out))) {
            for (Function f : seen) {
                DecompileResults r = di.decompileFunction(f, 120, monitor);
                pw.println("// ===== " + f.getName() + " @ " + f.getEntryPoint() + " level " + lvl.get(f));
                pw.println(r.decompileCompleted() ? r.getDecompiledFunction().getC() : "// decompile failed");
            }
        }
        println("dumped " + seen.size() + " functions to " + out);
    }
}
