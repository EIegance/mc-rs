package oracle;

import java.io.BufferedReader;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Map;

/**
 * Name translation for probes that run against Mojang's ORIGINAL obfuscated jars (DECISIONS D30).
 *
 * The probes are compiled against the deobfuscated "named" jar and then remapped to official names with
 * tiny-remapper, so ordinary references just work. Strings are not remapped: reflective lookups by name and names
 * written to golden files go through this class. The mappings (official -> named, inner classes in their nested
 * Outer$Inner form) come from the system property {@code oracle.mappings}; without it (running against a named jar)
 * names pass through unchanged.
 */
public final class Names {
    private Names() {}

    /** official class (internal name) -> named class (internal name) */
    private static final Map<String, String> CLASS_NAMED = new HashMap<String, String>();
    /** official owner + "." + named field -> official field */
    private static final Map<String, String> FIELD_OFFICIAL = new HashMap<String, String>();
    /** official owner + "." + official field -> named field */
    private static final Map<String, String> FIELD_NAMED = new HashMap<String, String>();
    /** official owner + "." + official method + official desc -> named method */
    private static final Map<String, String> METHOD_NAMED = new HashMap<String, String>();
    private static final boolean ACTIVE;

    static {
        String path = System.getProperty("oracle.mappings");
        ACTIVE = path != null;
        if (ACTIVE) {
            try (BufferedReader r = new BufferedReader(new InputStreamReader(new FileInputStream(path), "UTF-8"))) {
                String[] header = r.readLine().split("\t");
                int official = Arrays.asList(header).indexOf("official") - 3;
                int named = Arrays.asList(header).indexOf("named") - 3;
                String owner = null;
                for (String line; (line = r.readLine()) != null; ) {
                    String[] p = line.split("\t", -1);
                    if (p[0].equals("c")) {
                        owner = p[1 + official];
                        CLASS_NAMED.put(owner, p[1 + named].isEmpty() ? owner : p[1 + named]);
                    } else if (p.length > 2 && p[0].isEmpty() && owner != null && (p[1].equals("f") || p[1].equals("m"))) {
                        String off = p[3 + official], nam = p[3 + named].isEmpty() ? off : p[3 + named];
                        if (p[1].equals("f")) {
                            FIELD_OFFICIAL.put(owner + "." + nam, off);
                            FIELD_NAMED.put(owner + "." + off, nam);
                        } else {
                            METHOD_NAMED.put(owner + "." + off + p[2], nam);
                        }
                    }
                }
            } catch (Exception e) {
                throw new IllegalStateException("cannot read " + path, e);
            }
        }
    }

    private static String internal(Class<?> c) {
        return c.getName().replace('.', '/');
    }

    /** The named (deobfuscated) binary name of a class, with dots: net.minecraft.block.Block$Sounds. */
    public static String named(Class<?> c) {
        if (!ACTIVE) return c.getName();
        String n = CLASS_NAMED.get(internal(c));
        return (n == null ? internal(c) : n).replace('/', '.');
    }

    /** The named simple name: the part after the last '.' or '$'. */
    public static String simpleName(Class<?> c) {
        String n = named(c);
        return n.substring(Math.max(n.lastIndexOf('.'), n.lastIndexOf('$')) + 1);
    }

    /** {@code owner.getDeclaredField(named)} by the field's named name; made accessible. */
    public static Field field(Class<?> owner, String named) throws NoSuchFieldException {
        String off = ACTIVE ? FIELD_OFFICIAL.get(internal(owner) + "." + named) : named;
        Field f = owner.getDeclaredField(off == null ? named : off);
        f.setAccessible(true);
        return f;
    }

    /** The named name of a declared field. */
    public static String fieldName(Field f) {
        if (!ACTIVE) return f.getName();
        String n = FIELD_NAMED.get(internal(f.getDeclaringClass()) + "." + f.getName());
        return n == null ? f.getName() : n;
    }

    /** {@code owner.getDeclaredMethod(named, params)} by the method's named name; made accessible. */
    public static Method method(Class<?> owner, String named, Class<?>... params) throws NoSuchMethodException {
        for (Method m : owner.getDeclaredMethods()) {
            if (!Arrays.equals(m.getParameterTypes(), params)) continue;
            String n = ACTIVE ? mappedName(owner, m.getName() + descriptor(m)) : m.getName();
            if (n.equals(named)) {
                m.setAccessible(true);
                return m;
            }
        }
        throw new NoSuchMethodException(named(owner) + "." + named);
    }

    /**
     * The named name of the method with official name+descriptor {@code key} declared on {@code c}: overrides are
     * mapped where the method is first declared, so superclasses and interfaces are searched too.
     */
    private static String mappedName(Class<?> c, String key) {
        String n = lookup(c, key);
        return n != null ? n : key.substring(0, key.indexOf('('));
    }

    private static String lookup(Class<?> c, String key) {
        if (c == null) return null;
        String n = METHOD_NAMED.get(internal(c) + "." + key);
        if (n != null) return n;
        n = lookup(c.getSuperclass(), key);
        if (n != null) return n;
        for (Class<?> i : c.getInterfaces()) {
            n = lookup(i, key);
            if (n != null) return n;
        }
        return null;
    }

    /** Runs the class's static initializer (what {@code Class.forName(name)} did against the named jar). */
    public static void init(Class<?> c) throws ClassNotFoundException {
        Class.forName(c.getName(), true, c.getClassLoader());
    }

    private static String descriptor(Method m) {
        StringBuilder sb = new StringBuilder("(");
        for (Class<?> p : m.getParameterTypes()) sb.append(desc(p));
        return sb.append(')').append(desc(m.getReturnType())).toString();
    }

    private static String desc(Class<?> c) {
        if (c.isArray()) return c.getName().replace('.', '/');
        if (c == void.class) return "V";
        if (c == boolean.class) return "Z";
        if (c == byte.class) return "B";
        if (c == char.class) return "C";
        if (c == short.class) return "S";
        if (c == int.class) return "I";
        if (c == long.class) return "J";
        if (c == float.class) return "F";
        if (c == double.class) return "D";
        return "L" + internal(c) + ";";
    }
}
