package screens;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Properties;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.world.World;
import oracle.Names;

/**
 * Entities of a scene (D170): the scene file lists them as {@code e1=<kind> <x> <y> <z> key=value ...} lines (the Rust
 * client reads the same lines). The original entity is built client-side with its public constructor, put into the
 * client world, and re-pinned after every client tick: the fields the renderers read (position, rotations, limb
 * swing, ticks, hurt / death timers, the kind's own state) are set from the line, so the frame shows exactly the pose
 * the line describes whatever the client's tick did to the entity.
 */
final class SceneEntities {
    private SceneEntities() {}

    /** The camera's own player and the scene's entity lines (a fishing bobber's {@code thrower=me} / {@code thrower=<N>}). */
    static Entity me;
    static List<Spec> all;

    static final class Spec {
        final int index;
        final String kind;
        final double x, y, z;
        final Map<String, String> kv = new LinkedHashMap<String, String>();
        Entity entity;

        Spec(int index, String line) {
            this.index = index;
            String[] t = line.trim().split("\\s+");
            this.kind = t[0];
            this.x = Double.parseDouble(t[1]);
            this.y = Double.parseDouble(t[2]);
            this.z = Double.parseDouble(t[3]);
            for (int i = 4; i < t.length; i++) {
                int eq = t[i].indexOf('=');
                kv.put(t[i].substring(0, eq), t[i].substring(eq + 1));
            }
        }

        boolean has(String k) {
            return kv.containsKey(k);
        }

        double d(String k, double def) {
            return kv.containsKey(k) ? Double.parseDouble(kv.get(k)) : def;
        }

        float f(String k, float def) {
            return kv.containsKey(k) ? Float.parseFloat(kv.get(k)) : def;
        }

        int i(String k, int def) {
            return kv.containsKey(k) ? Integer.parseInt(kv.get(k)) : def;
        }

        boolean b(String k) {
            return kv.containsKey(k) && !kv.get(k).equals("0") && !kv.get(k).equals("false");
        }

        String s(String k, String def) {
            return kv.containsKey(k) ? kv.get(k) : def;
        }
    }

    static List<Spec> parse(Properties scene) {
        List<Spec> out = new ArrayList<Spec>();
        for (int n = 1; scene.getProperty("e" + n) != null; n++) {
            out.add(new Spec(n, scene.getProperty("e" + n)));
        }
        return out;
    }

    // ---- reflection (the original jar's members are not public: D155)

    static Field field(Class<?> c, String named) {
        for (Class<?> k = c; k != null; k = k.getSuperclass()) {
            try {
                return Names.field(k, named);
            } catch (NoSuchFieldException e) {
                // try the superclass
            }
        }
        throw new IllegalStateException("no field " + named + " in " + c);
    }

    static void set(Object o, String named, Object v) {
        try {
            Field f = field(o.getClass(), named);
            Class<?> t = f.getType();
            if (v instanceof Number) {
                Number n = (Number) v;
                if (t == float.class) {
                    f.setFloat(o, n.floatValue());
                } else if (t == int.class) {
                    f.setInt(o, n.intValue());
                } else if (t == double.class) {
                    f.setDouble(o, n.doubleValue());
                } else if (t == byte.class) {
                    f.setByte(o, n.byteValue());
                } else if (t == short.class) {
                    f.setShort(o, n.shortValue());
                } else if (t == long.class) {
                    f.setLong(o, n.longValue());
                } else {
                    f.set(o, v);
                }
            } else if (v instanceof Boolean) {
                f.setBoolean(o, (Boolean) v);
            } else {
                f.set(o, v);
            }
        } catch (Exception e) {
            throw new RuntimeException("set " + named + " on " + o.getClass(), e);
        }
    }

    static Object get(Object o, String named) {
        try {
            return field(o.getClass(), named).get(o);
        } catch (Exception e) {
            throw new RuntimeException("get " + named + " on " + o.getClass(), e);
        }
    }

    static Method method(Class<?> c, String named, Class<?>... params) {
        for (Class<?> k = c; k != null; k = k.getSuperclass()) {
            try {
                return Names.method(k, named, params);
            } catch (NoSuchMethodException e) {
                // try the superclass
            }
        }
        throw new IllegalStateException("no method " + named + " in " + c);
    }

    /** Calls the method by named name; the parameter types come from the arguments (Integer -> int, Float -> float, Boolean -> boolean). */
    static Object call(Object o, String named, Object... args) {
        Class<?>[] types = new Class<?>[args.length];
        for (int i = 0; i < args.length; i++) {
            Object a = args[i];
            if (a instanceof Integer) {
                types[i] = int.class;
            } else if (a instanceof Float) {
                types[i] = float.class;
            } else if (a instanceof Double) {
                types[i] = double.class;
            } else if (a instanceof Boolean) {
                types[i] = boolean.class;
            } else if (a instanceof Byte) {
                types[i] = byte.class;
            } else if (a instanceof Short) {
                types[i] = short.class;
            } else {
                types[i] = a.getClass();
            }
        }
        try {
            return method(o.getClass(), named, types).invoke(o, args);
        } catch (Exception e) {
            throw new RuntimeException("call " + named + " on " + o.getClass(), e);
        }
    }

    // ---- building

    static Entity create(World world, Spec s) {
        Entity e = SceneKinds.build(world, s);
        s.entity = e;
        e.world = world;
        if (!s.kind.equals("painting") && !s.kind.equals("knot") && !s.kind.equals("itemframe")) {
            e.setPosition(s.x, s.y, s.z);
        }
        return e;
    }

    /** Everything the renderers read, set from the line (called after every client tick). */
    static void pin(Spec s) {
        Entity e = s.entity;
        if (s.kind.equals("painting") || s.kind.equals("knot") || s.kind.equals("itemframe")) {
            // a hanging entity's place comes from its block position and direction
            return;
        }
        e.x = s.x;
        e.y = s.y;
        e.z = s.z;
        // the previous tick's position and angles (the renderers interpolate towards the current ones by the partial tick)
        e.lastX = e.prevX = s.d("px", s.x);
        e.lastY = e.prevY = s.d("py", s.y);
        e.lastZ = e.prevZ = s.d("pz", s.z);
        e.velocityX = e.velocityY = e.velocityZ = 0.0;
        e.setPosition(s.x, s.y, s.z);
        float yaw = s.f("yaw", 0.0F);
        e.yaw = yaw;
        e.lastYaw = s.f("lyaw", yaw);
        e.pitch = s.f("pitch", 0.0F);
        e.lastPitch = s.f("lpitch", e.pitch);
        e.ticks = s.i("ticks", 100);
        e.onGround = !s.b("air");
        e.fallDistance = 0.0F;
        if (s.has("invisible")) {
            e.setInvisible(s.b("invisible"));
        }
        if (s.has("onfire")) {
            set(e, "onFireTimer", s.i("onfire", 0));
        }
        if (e instanceof LivingEntity) {
            LivingEntity l = (LivingEntity) e;
            l.bodyYaw = s.f("body", yaw);
            l.lastBodyYaw = s.f("lbody", l.bodyYaw);
            l.headYaw = s.f("head", yaw);
            l.lastHeadYaw = s.f("lhead", l.headYaw);
            l.walkAnimationProgress = s.f("swing", 0.0F);
            l.walkAnimationSpeed = s.f("amount", 0.0F);
            l.lastWalkAnimationSpeed = s.f("lamount", l.walkAnimationSpeed);
            l.damagedTimer = s.i("hurt", 0);
            l.deathTicks = s.i("death", 0);
            l.attackAnimationProgress = s.f("attack", 0.0F);
            l.lastAttackAnimationProgress = s.f("lattack", l.attackAnimationProgress);
        }
        SceneKinds.pin(s);
    }
}
