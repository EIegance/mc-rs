import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.commons.ClassRemapper;
import org.objectweb.asm.commons.Remapper;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.FieldNode;
import org.objectweb.asm.tree.IincInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.TryCatchBlockNode;
import org.objectweb.asm.util.Textifier;
import org.objectweb.asm.util.TraceMethodVisitor;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Enumeration;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.regex.Pattern;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/**
 * Compares two jars (or a jar and a class directory) method by method, ignoring debug info
 * (line numbers, local variable tables), constant-pool layout, label offsets and throws clauses.
 *
 * Usage: BytecodeDiff [--ignore-access] <expected.jar> <actual.jar|classes-dir> <prefix> [report-file]
 *
 * --ignore-access masks public/protected/private bits (used to check AccessWidener changed nothing else).
 *
 * Anonymous classes (Outer$N) are paired by content rather than by number, because their numbering
 * depends on source order and carries no meaning at runtime.
 *
 * Differing methods are split into two buckets:
 *   flow - same multiset of effectful instructions (calls, field access, constants, arithmetic,
 *          allocation, casts); only branch layout, local slots and return placement differ.
 *          Typically decompiler restructuring; still needs behavioral (oracle) testing.
 *   ops  - an effectful instruction differs. Review these first.
 *
 * "expected" is the remapped original; "actual" is what we compiled. Exit code 0 only if every
 * non-synthetic method is present and identical.
 */
public class BytecodeDiff {

    static boolean ignoreAccess;
    static final Pattern ANON = Pattern.compile(".*\\$\\d+$");

    static int vis(int access) {
        return ignoreAccess ? access & ~(Opcodes.ACC_PUBLIC | Opcodes.ACC_PROTECTED | Opcodes.ACC_PRIVATE) : access;
    }

    public static void main(String[] args) throws IOException {
        if (args.length > 0 && args[0].equals("--ignore-access")) {
            ignoreAccess = true;
            args = java.util.Arrays.copyOfRange(args, 1, args.length);
        }
        if (args.length < 3) {
            System.err.println("usage: BytecodeDiff [--ignore-access] <expected.jar> <actual.jar|dir> <prefix> [report]");
            System.exit(2);
        }
        Map<String, ClassNode> expected = nodes(load(args[0], args[2]), null);
        Map<String, byte[]> actualBytes = load(args[1], args[2]);
        Map<String, String> renames = pairAnonymous(expected, nodes(actualBytes, null));
        Map<String, ClassNode> actual = nodes(actualBytes, renames);
        StringBuilder report = new StringBuilder();

        int methodsSame = 0, flowDiff = 0, opsDiff = 0, methodsMissing = 0, methodsExtra = 0;
        int syntheticDiff = 0, fieldDiff = 0, classesMissing = 0, classHeaderDiff = 0;
        int bridgesMissing = 0, bridgesExtra = 0, fieldRefDiff = 0;
        StringBuilder flowReport = new StringBuilder(), opsReport = new StringBuilder();

        for (Map.Entry<String, ClassNode> e : expected.entrySet()) {
            ClassNode exp = e.getValue();
            ClassNode act = actual.get(e.getKey());
            if (act == null) {
                classesMissing++;
                report.append("MISSING CLASS ").append(e.getKey()).append('\n');
                continue;
            }
            if (!classHeader(exp).equals(classHeader(act))) {
                classHeaderDiff++;
                report.append("CLASS HEADER ").append(e.getKey()).append("\n  expected: ")
                        .append(classHeader(exp)).append("\n  actual:   ").append(classHeader(act)).append('\n');
            }
            if (!fields(exp).equals(fields(act))) {
                fieldDiff++;
                report.append("FIELDS ").append(e.getKey()).append("\n  expected: ").append(fields(exp))
                        .append("\n  actual:   ").append(fields(act)).append('\n');
            }
            Map<String, MethodNode> em = methods(exp), am = methods(act);
            for (Map.Entry<String, MethodNode> me : em.entrySet()) {
                MethodNode a = am.get(me.getKey());
                boolean synthetic = (me.getValue().access & Opcodes.ACC_SYNTHETIC) != 0;
                String id = e.getKey() + "." + me.getKey();
                if (a == null) {
                    if (synthetic && isBridge(me.getValue())) {
                        bridgesMissing++;
                        report.append("MISSING BRIDGE ").append(id).append('\n');
                        continue;
                    }
                    if (synthetic) { syntheticDiff++; continue; }
                    methodsMissing++;
                    report.append("MISSING METHOD ").append(id).append('\n');
                    continue;
                }
                // Field resolution: which declared field each access really reaches. Differences mean the source
                // reads/writes another field (e.g. a subclass field shadowing a superclass field with the same name).
                List<String> ef = fieldRefs(me.getValue(), expected), af = fieldRefs(a, actual);
                if (!ef.equals(af)) {
                    fieldRefDiff++;
                    List<String> missing = new ArrayList<String>(ef), extra = new ArrayList<String>(af);
                    for (String s : af) missing.remove(s);
                    for (String s : ef) extra.remove(s);
                    report.append("FIELDREF ").append(id).append("\n");
                    for (String s : missing) report.append("  - ").append(s).append('\n');
                    for (String s : extra) report.append("  + ").append(s).append('\n');
                }
                String et = text(me.getValue()), at = text(a);
                if (et.equals(at)) {
                    methodsSame++;
                } else if (synthetic) {
                    syntheticDiff++;
                } else if (ops(me.getValue(), expected).equals(ops(a, actual))) {
                    flowDiff++;
                    flowReport.append("FLOW ").append(id).append('\n');
                } else {
                    opsDiff++;
                    opsReport.append("OPS ").append(id).append('\n').append(opsDelta(me.getValue(), expected, a, actual));
                }
            }
            for (String k : am.keySet()) {
                if (em.containsKey(k)) continue;
                MethodNode extra = am.get(k);
                if ((extra.access & Opcodes.ACC_SYNTHETIC) == 0) {
                    methodsExtra++;
                    report.append("EXTRA METHOD ").append(e.getKey()).append('.').append(k).append('\n');
                } else if (isBridge(extra)) {
                    bridgesExtra++;
                    report.append("EXTRA BRIDGE ").append(e.getKey()).append('.').append(k).append('\n');
                }
            }
        }
        TreeSet<String> extraClasses = new TreeSet<String>(actual.keySet());
        extraClasses.removeAll(expected.keySet());
        for (String c : extraClasses) report.append("EXTRA CLASS ").append(c).append('\n');

        int total = methodsSame + flowDiff + opsDiff;
        String summary = String.format(
                "classes: %d expected, %d missing, %d extra, %d header diffs, %d field diffs, %d anonymous renumbered%n"
                        + "methods: %d compared: %d identical, %d flow-only diffs, %d ops diffs; %d missing, %d extra;"
                        + " bridges: %d missing, %d extra; field-resolution diffs: %d"
                        + " (other synthetic diffs ignored: %d)%n",
                expected.size(), classesMissing, extraClasses.size(), classHeaderDiff, fieldDiff, renames.size(),
                total, methodsSame, flowDiff, opsDiff, methodsMissing, methodsExtra, bridgesMissing, bridgesExtra,
                fieldRefDiff, syntheticDiff);
        System.out.print(summary);
        if (args.length > 3) {
            String full = summary + "\n" + report + "\n" + opsReport + "\n" + flowReport;
            java.nio.file.Files.write(java.nio.file.Paths.get(args[3]), full.getBytes("UTF-8"));
        }
        boolean clean = classesMissing == 0 && extraClasses.isEmpty() && classHeaderDiff == 0 && fieldDiff == 0
                && flowDiff == 0 && opsDiff == 0 && methodsMissing == 0 && methodsExtra == 0
                && bridgesMissing == 0 && bridgesExtra == 0 && fieldRefDiff == 0;
        System.exit(clean ? 0 : 1);
    }

    // ------------------------------------------------------------------ anonymous class pairing

    /** Returns actual-name -> expected-name for anonymous classes whose numbers differ. */
    static Map<String, String> pairAnonymous(Map<String, ClassNode> expected, Map<String, ClassNode> actual) {
        Map<String, List<String>> expByOuter = anonByOuter(expected.keySet());
        Map<String, List<String>> actByOuter = anonByOuter(actual.keySet());
        Map<String, String> renames = new TreeMap<String, String>();
        for (Map.Entry<String, List<String>> e : expByOuter.entrySet()) {
            List<String> candidates = actByOuter.get(e.getKey());
            if (candidates == null) continue;
            Set<String> used = new HashSet<String>();
            Map<String, String> pairing = new HashMap<String, String>();
            // Pass 1: same number and same shape. Pass 2: best content match among same shape.
            for (String exp : e.getValue()) {
                if (actual.containsKey(exp) && shape(expected.get(exp)).equals(shape(actual.get(exp)))) {
                    pairing.put(exp, exp);
                    used.add(exp);
                }
            }
            for (String exp : e.getValue()) {
                if (pairing.containsKey(exp)) continue;
                String best = null;
                int bestScore = -1;
                for (String act : candidates) {
                    if (used.contains(act) || !shape(expected.get(exp)).equals(shape(actual.get(act)))) continue;
                    int score = sameMethods(expected.get(exp), expected, actual.get(act), actual);
                    if (score > bestScore) { best = act; bestScore = score; }
                }
                if (best != null) {
                    pairing.put(exp, best);
                    used.add(best);
                }
            }
            for (Map.Entry<String, String> p : pairing.entrySet()) {
                if (!p.getKey().equals(p.getValue())) renames.put(p.getValue(), p.getKey());
            }
        }
        // Names freed by a rename but not claimed would collide; park them under a unique name.
        Set<String> targets = new HashSet<String>(renames.values());
        for (String name : new ArrayList<String>(actual.keySet())) {
            if (targets.contains(name) && !renames.containsKey(name)) renames.put(name, name + "$unpaired");
        }
        return renames;
    }

    static Map<String, List<String>> anonByOuter(Set<String> names) {
        Map<String, List<String>> out = new TreeMap<String, List<String>>();
        for (String n : names) {
            if (!ANON.matcher(n).matches()) continue;
            String outer = n.substring(0, n.lastIndexOf('$'));
            List<String> l = out.get(outer);
            if (l == null) out.put(outer, l = new ArrayList<String>());
            l.add(n);
        }
        return out;
    }

    static String shape(ClassNode c) {
        TreeSet<String> ms = new TreeSet<String>();
        for (MethodNode m : c.methods) {
            if ((m.access & Opcodes.ACC_SYNTHETIC) == 0 && !m.name.equals("<init>")) ms.add(m.name + m.desc);
        }
        TreeSet<String> fs = new TreeSet<String>();
        for (FieldNode f : c.fields) {
            if ((f.access & Opcodes.ACC_SYNTHETIC) == 0) fs.add(f.desc);
        }
        return c.superName + " " + c.interfaces + " " + ms + " " + fs;
    }

    static int sameMethods(ClassNode a, Map<String, ClassNode> aSide, ClassNode b, Map<String, ClassNode> bSide) {
        Map<String, MethodNode> bm = methods(b);
        int n = 0;
        for (MethodNode m : a.methods) {
            MethodNode o = bm.get(m.name + m.desc);
            if (o != null && ops(m, aSide).equals(ops(o, bSide))) n++;
        }
        return n;
    }

    // ------------------------------------------------------------------ loading

    static Map<String, byte[]> load(String path, String prefix) throws IOException {
        Map<String, byte[]> out = new TreeMap<String, byte[]>();
        java.io.File f = new java.io.File(path);
        if (f.isDirectory()) {
            loadDir(f, f, prefix, out);
        } else {
            ZipFile zip = new ZipFile(f);
            try {
                for (Enumeration<? extends ZipEntry> en = zip.entries(); en.hasMoreElements(); ) {
                    ZipEntry ze = en.nextElement();
                    if (ze.getName().endsWith(".class") && ze.getName().startsWith(prefix)) {
                        InputStream in = zip.getInputStream(ze);
                        try {
                            out.put(ze.getName(), readAll(in));
                        } finally {
                            in.close();
                        }
                    }
                }
            } finally {
                zip.close();
            }
        }
        return out;
    }

    static void loadDir(java.io.File root, java.io.File dir, String prefix, Map<String, byte[]> out)
            throws IOException {
        java.io.File[] children = dir.listFiles();
        if (children == null) return;
        for (java.io.File c : children) {
            if (c.isDirectory()) {
                loadDir(root, c, prefix, out);
            } else if (c.getName().endsWith(".class")) {
                String rel = root.toURI().relativize(c.toURI()).getPath();
                if (rel.startsWith(prefix)) out.put(rel, java.nio.file.Files.readAllBytes(c.toPath()));
            }
        }
    }

    static Map<String, ClassNode> nodes(Map<String, byte[]> classes, Map<String, String> renames) {
        Map<String, ClassNode> out = new TreeMap<String, ClassNode>();
        for (byte[] bytes : classes.values()) {
            ClassNode node = new ClassNode();
            ClassReader reader = new ClassReader(bytes);
            int flags = ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES;
            if (renames == null || renames.isEmpty()) {
                reader.accept(node, flags);
            } else {
                reader.accept(new ClassRemapper(node, prefixRemapper(renames)), flags);
            }
            out.put(node.name, node);
        }
        return out;
    }

    /** Renames a class and everything nested in it (Outer$5 -> Outer$10 also maps Outer$5$1 -> Outer$10$1). */
    static Remapper prefixRemapper(final Map<String, String> renames) {
        return new Remapper() {
            @Override
            public String map(String name) {
                String exact = renames.get(name);
                if (exact != null) return exact;
                for (int i = name.lastIndexOf('$'); i > 0; i = name.lastIndexOf('$', i - 1)) {
                    String outer = renames.get(name.substring(0, i));
                    if (outer != null) return outer + name.substring(i);
                }
                return name;
            }
        };
    }

    static byte[] readAll(InputStream in) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = in.read(buf)) > 0) bos.write(buf, 0, n);
        return bos.toByteArray();
    }

    // ------------------------------------------------------------------ comparison

    /** Access flags (minus ACC_SUPER/SYNTHETIC noise), super class and interfaces. Version is ignored. */
    static String classHeader(ClassNode c) {
        int access = vis(c.access & ~(Opcodes.ACC_SUPER | Opcodes.ACC_SYNTHETIC));
        return Integer.toHexString(access) + " " + c.superName + " " + c.interfaces;
    }

    static String fields(ClassNode c) {
        TreeSet<String> s = new TreeSet<String>();
        for (FieldNode f : c.fields) {
            if ((f.access & Opcodes.ACC_SYNTHETIC) != 0) continue;
            s.add(Integer.toHexString(vis(f.access)) + " " + f.name + " " + f.desc + " =" + f.value);
        }
        return s.toString();
    }

    static Map<String, MethodNode> methods(ClassNode c) {
        Map<String, MethodNode> m = new TreeMap<String, MethodNode>();
        for (MethodNode mn : c.methods) m.put(mn.name + mn.desc, mn);
        return m;
    }

    /** Instruction listing with labels renamed in order of appearance. Access flags included. */
    static String text(MethodNode m) {
        Textifier t = new Textifier();
        TraceMethodVisitor v = new TraceMethodVisitor(t);
        for (AbstractInsnNode insn = m.instructions.getFirst(); insn != null; insn = insn.getNext()) {
            insn.accept(v);
        }
        for (TryCatchBlockNode tcb : m.tryCatchBlocks) tcb.accept(v);
        StringWriter sw = new StringWriter();
        PrintWriter pw = new PrintWriter(sw);
        // Exceptions (throws clauses) are deliberately ignored: they do not affect execution.
        pw.println("access " + Integer.toHexString(vis(m.access & ~Opcodes.ACC_SYNTHETIC)));
        t.print(pw);
        pw.flush();
        return sw.toString();
    }

    /**
     * Sorted multiset of effectful instructions: drops labels, jumps, local loads/stores and returns.
     * Normalized so naming-only differences do not count: references to synthetic members (outer-this
     * fields, access$NNN accessors, switch-map tables) lose their names, and calls on JDK types lose
     * their owner (List.add vs ArrayList.add on the same object is the same call).
     */
    static List<String> ops(MethodNode m, Map<String, ClassNode> side) {
        List<String> out = new ArrayList<String>();
        for (AbstractInsnNode insn = m.instructions.getFirst(); insn != null; insn = insn.getNext()) {
            int op = insn.getOpcode();
            int type = insn.getType();
            if (op < 0 || type == AbstractInsnNode.JUMP_INSN || type == AbstractInsnNode.VAR_INSN) continue;
            if (op >= Opcodes.IRETURN && op <= Opcodes.RETURN) continue;
            if (type == AbstractInsnNode.IINC_INSN) {
                out.add("IINC " + ((IincInsnNode) insn).incr);
                continue;
            }
            if (type == AbstractInsnNode.FIELD_INSN) {
                FieldInsnNode f = (FieldInsnNode) insn;
                if (syntheticField(side, f.owner, f.name)) {
                    out.add(op + " synthetic-field " + f.desc);
                    continue;
                }
            }
            if (type == AbstractInsnNode.METHOD_INSN) {
                MethodInsnNode mi = (MethodInsnNode) insn;
                if (syntheticMethod(side, mi.owner, mi.name, mi.desc)) {
                    out.add("call synthetic-method " + mi.desc);
                    continue;
                }
                if (mi.owner.startsWith("java/") && op != Opcodes.INVOKESTATIC && op != Opcodes.INVOKESPECIAL) {
                    out.add("call jdk " + mi.name + mi.desc);
                    continue;
                }
            }
            Textifier t = new Textifier();
            insn.accept(new TraceMethodVisitor(t));
            StringWriter sw = new StringWriter();
            t.print(new PrintWriter(sw));
            out.add(sw.toString().trim());
        }
        Collections.sort(out);
        return out;
    }

    /**
     * Synthetic instance methods are bridges/delegating overrides; they change virtual dispatch, so they must
     * match. Static synthetics (access$NNN accessors) are compiler plumbing and differ between compilers.
     */
    static boolean isBridge(MethodNode m) {
        return (m.access & Opcodes.ACC_SYNTHETIC) != 0 && (m.access & Opcodes.ACC_STATIC) == 0
                && !m.name.startsWith("<");
    }

    /**
     * Sorted multiset of field accesses resolved to the class that declares the field (JVM field resolution:
     * the owner, then its superinterfaces' static fields are ignored here, then superclasses). Accesses to
     * synthetic fields are normalized as in ops(); fields outside the compared classes keep their owner.
     */
    static List<String> fieldRefs(MethodNode m, Map<String, ClassNode> side) {
        List<String> out = new ArrayList<String>();
        for (AbstractInsnNode insn = m.instructions.getFirst(); insn != null; insn = insn.getNext()) {
            if (insn.getType() != AbstractInsnNode.FIELD_INSN) continue;
            FieldInsnNode f = (FieldInsnNode) insn;
            if (syntheticField(side, f.owner, f.name)) continue;
            String decl = f.owner;
            for (String c = f.owner; c != null && side.containsKey(c); c = side.get(c).superName) {
                boolean found = false;
                for (FieldNode fn : side.get(c).fields) {
                    if (fn.name.equals(f.name) && fn.desc.equals(f.desc)) { found = true; break; }
                }
                if (found) { decl = c; break; }
            }
            out.add(insn.getOpcode() + " " + decl + "." + f.name + ":" + f.desc);
        }
        Collections.sort(out);
        return out;
    }

    static boolean syntheticField(Map<String, ClassNode> side, String owner, String name) {
        ClassNode c = side.get(owner);
        if (c == null) return false;
        if ((c.access & Opcodes.ACC_SYNTHETIC) != 0) return true;
        for (FieldNode f : c.fields) {
            if (f.name.equals(name)) return (f.access & Opcodes.ACC_SYNTHETIC) != 0;
        }
        return false;
    }

    static boolean syntheticMethod(Map<String, ClassNode> side, String owner, String name, String desc) {
        ClassNode c = side.get(owner);
        if (c == null) return false;
        for (MethodNode m : c.methods) {
            if (m.name.equals(name) && m.desc.equals(desc)) return (m.access & Opcodes.ACC_SYNTHETIC) != 0;
        }
        return false;
    }

    static String opsDelta(MethodNode expected, Map<String, ClassNode> eSide, MethodNode actual,
                           Map<String, ClassNode> aSide) {
        List<String> eOps = ops(expected, eSide), aOps = ops(actual, aSide);
        List<String> missing = new ArrayList<String>(eOps);
        List<String> extra = new ArrayList<String>(aOps);
        for (String s : aOps) missing.remove(s);
        for (String s : eOps) extra.remove(s);
        StringBuilder sb = new StringBuilder();
        int shown = 0;
        for (String s : missing) if (shown++ < 15) sb.append("  - ").append(s).append('\n');
        for (String s : extra) if (shown++ < 30) sb.append("  + ").append(s).append('\n');
        return sb.toString();
    }
}
