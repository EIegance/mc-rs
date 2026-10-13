package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.MobEntity;

/** Helpers of the D157 scenarios (golems, zombie villagers, the siege). */
final class D157 {
    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    /** A mob of an entity id at a position, added to the world; recorded as {@code mobat i:tick i:kind d:x d:y d:z f:yaw i:0}. */
    static MobEntity place(Scenario.Ctx c, int kind, double x, double y, double z, float yaw) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.world.addEntity(m);
        c.lines.add("mobat i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " i:0");
        return m;
    }

    /** The first entity of a class (lowest network id), or null. */
    static Entity first(Scenario.Ctx c, Class<?> cls) {
        Entity best = null;
        for (Object o : c.world.entities) {
            Entity e = (Entity) o;
            if (cls.isInstance(e) && (best == null || e.networkId < best.networkId)) best = e;
        }
        return best;
    }

    /** The entities of a class by network id. */
    static java.util.List<Entity> all(Scenario.Ctx c, Class<?> cls) {
        java.util.List<Entity> l = new java.util.ArrayList<Entity>();
        for (Object o : c.world.entities) {
            if (cls.isInstance(o)) l.add((Entity) o);
        }
        java.util.Collections.sort(l, new java.util.Comparator<Entity>() {
            public int compare(Entity a, Entity b) {
                return Integer.compare(a.networkId, b.networkId);
            }
        });
        return l;
    }

    /** The stone box of "nightspawn" around the player (px, py, pz): nothing sees in or gets in. */
    static void box(ScenarioVillage s, Scenario.Ctx c) {
        s.fill(c, s.px - 1, s.py - 1, s.pz - 1, s.px + 1, s.py + 2, s.pz - 1, 1, 0);
        s.fill(c, s.px - 1, s.py - 1, s.pz + 1, s.px + 1, s.py + 2, s.pz + 1, 1, 0);
        s.fill(c, s.px - 1, s.py - 1, s.pz, s.px - 1, s.py + 2, s.pz, 1, 0);
        s.fill(c, s.px + 1, s.py - 1, s.pz, s.px + 1, s.py + 2, s.pz, 1, 0);
        s.fill(c, s.px, s.py + 2, s.pz, s.px, s.py + 2, s.pz, 1, 0);
    }
}
