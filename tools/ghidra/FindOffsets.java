// Decompile every function whose instructions use any of the given scalar offsets.
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.scalar.Scalar;
import java.io.*;
import java.util.*;

public class FindOffsets extends GhidraScript {
    public void run() throws Exception {
        String[] a = getScriptArgs();
        String out = a[0];
        Set<Long> want = new HashSet<>();
        for (int i = 1; i < a.length; i++) want.add(Long.decode(a[i]));
        Map<Function, Set<Long>> hits = new LinkedHashMap<>();
        InstructionIterator it = currentProgram.getListing().getInstructions(true);
        while (it.hasNext()) {
            Instruction ins = it.next();
            for (int op = 0; op < ins.getNumOperands(); op++) {
                for (Object o : ins.getOpObjects(op)) {
                    if (o instanceof Scalar && want.contains(((Scalar) o).getUnsignedValue())) {
                        Function f = getFunctionContaining(ins.getAddress());
                        if (f != null) hits.computeIfAbsent(f, k -> new TreeSet<>()).add(((Scalar) o).getUnsignedValue());
                    }
                }
            }
        }
        DecompInterface di = new DecompInterface();
        di.openProgram(currentProgram);
        try (PrintWriter pw = new PrintWriter(new FileWriter(out))) {
            for (Map.Entry<Function, Set<Long>> e : hits.entrySet()) {
                Function f = e.getKey();
                StringBuilder sb = new StringBuilder();
                for (Long v : e.getValue()) sb.append(String.format("0x%x ", v));
                pw.println("// ===== " + f.getName() + " @ " + f.getEntryPoint() + " uses " + sb);
                DecompileResults r = di.decompileFunction(f, 120, monitor);
                pw.println(r.decompileCompleted() ? r.getDecompiledFunction().getC() : "// decompile failed");
            }
        }
        println("found " + hits.size() + " functions");
    }
}
