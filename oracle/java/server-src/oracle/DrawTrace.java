package oracle;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicLong;

/**
 * A debugging aid: a {@code java.util.Random} that logs the caller of every draw (the first game frames of the stack), installed in place
 * of an entity's own Random ({@link #install}); {@link #drain} gives the lines, which the scenario adds to the golden as {@code rdraw}.
 */
final class DrawTrace extends java.util.Random {
    static final List<String> LINES = new ArrayList<String>();
    final String label;

    DrawTrace(String label) {
        super(0L);
        this.label = label;
    }

    @Override
    protected int next(int bits) {
        StringBuilder sb = new StringBuilder(label);
        int n = 0;
        for (StackTraceElement f : new Throwable().getStackTrace()) {
            String cn = f.getClassName();
            if (cn.startsWith("net.minecraft") || cn.startsWith("oracle") || cn.length() <= 3) {
                String shown = cn.substring(cn.lastIndexOf('.') + 1);
                if (cn.length() <= 3) {
                    try {
                        shown = Names.simpleName(Class.forName(cn, false, DrawTrace.class.getClassLoader())) + "(" + cn + ")";
                    } catch (Throwable t) {
                        // keep the official name
                    }
                }
                sb.append(' ').append(shown).append('.').append(f.getMethodName()).append(':').append(f.getLineNumber());
                if (++n >= 30) break;
            }
        }
        synchronized (LINES) {
            LINES.add(sb.toString());
        }
        return super.next(bits);
    }

    /** Replaces the entity's Random by a tracing one with the same state. */
    static void install(net.minecraft.entity.Entity e, String label) throws Exception {
        java.lang.reflect.Field f = Names.field(net.minecraft.entity.Entity.class, "random");
        f.setAccessible(true);
        java.util.Random old = (java.util.Random) f.get(e);
        java.lang.reflect.Field sf = java.util.Random.class.getDeclaredField("seed");
        sf.setAccessible(true);
        DrawTrace t = new DrawTrace(label);
        ((AtomicLong) sf.get(t)).set(((AtomicLong) sf.get(old)).get());
        f.set(e, t);
    }

    /** Replaces a world's Random ({@code World.random}) by a tracing one with the same state. */
    static void installWorld(net.minecraft.world.World w, String label) throws Exception {
        java.lang.reflect.Field f = Names.field(net.minecraft.world.World.class, "random");
        f.setAccessible(true);
        java.util.Random old = (java.util.Random) f.get(w);
        java.lang.reflect.Field sf = java.util.Random.class.getDeclaredField("seed");
        sf.setAccessible(true);
        DrawTrace t = new DrawTrace(label);
        ((AtomicLong) sf.get(t)).set(((AtomicLong) sf.get(old)).get());
        f.set(w, t);
    }

    static List<String> drain() {
        synchronized (LINES) {
            List<String> out = new ArrayList<String>(LINES);
            LINES.clear();
            return out;
        }
    }
}
