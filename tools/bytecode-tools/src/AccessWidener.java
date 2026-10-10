import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldNode;
import org.objectweb.asm.tree.InnerClassNode;
import org.objectweb.asm.tree.MethodNode;

import java.io.ByteArrayOutputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.Enumeration;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import java.util.zip.ZipOutputStream;

/**
 * Makes package-private and protected classes, fields and methods public. Private members are left alone.
 *
 * Why: in the obfuscated jars almost every class lives in the default package, so package-private
 * members are shared and package-private methods override each other. Remapping spreads classes over
 * real packages, which would break both (IllegalAccessError, and package-private methods silently no
 * longer overriding). Widening to public restores the original linkage. Private stays private because
 * widening it could create overrides that never existed.
 *
 * Usage: AccessWidener <in.jar> <out.jar> <prefix>   (only classes whose name starts with prefix)
 */
public class AccessWidener {

    static final int VISIBILITY = Opcodes.ACC_PUBLIC | Opcodes.ACC_PROTECTED | Opcodes.ACC_PRIVATE;

    static int widen(int access) {
        if ((access & Opcodes.ACC_PRIVATE) != 0) return access;
        return (access & ~VISIBILITY) | Opcodes.ACC_PUBLIC;
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 3) {
            System.err.println("usage: AccessWidener <in.jar> <out.jar> <prefix>");
            System.exit(2);
        }
        String prefix = args[2];
        int classes = 0;
        ZipFile in = new ZipFile(args[0]);
        ZipOutputStream out = new ZipOutputStream(new FileOutputStream(args[1]));
        try {
            for (Enumeration<? extends ZipEntry> en = in.entries(); en.hasMoreElements(); ) {
                ZipEntry ze = en.nextElement();
                byte[] data = readAll(in.getInputStream(ze));
                if (ze.getName().endsWith(".class") && ze.getName().startsWith(prefix)) {
                    data = transform(data);
                    classes++;
                }
                ZipEntry copy = new ZipEntry(ze.getName());
                copy.setTime(ze.getTime());
                out.putNextEntry(copy);
                out.write(data);
                out.closeEntry();
            }
        } finally {
            out.close();
            in.close();
        }
        System.out.println("widened " + classes + " classes");
    }

    static byte[] transform(byte[] bytes) {
        ClassNode node = new ClassNode();
        new ClassReader(bytes).accept(node, 0);
        node.access = widen(node.access);
        for (FieldNode f : node.fields) f.access = widen(f.access);
        for (MethodNode m : node.methods) {
            if (!m.name.equals("<clinit>")) m.access = widen(m.access);
        }
        for (InnerClassNode ic : node.innerClasses) ic.access = widen(ic.access);
        // No COMPUTE_* flags: max stack/locals and frames are written back exactly as read.
        ClassWriter w = new ClassWriter(0);
        node.accept(w);
        return w.toByteArray();
    }

    static byte[] readAll(InputStream in) throws IOException {
        try {
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) > 0) bos.write(buf, 0, n);
            return bos.toByteArray();
        } finally {
            in.close();
        }
    }
}
