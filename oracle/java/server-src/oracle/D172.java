package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.entity.living.attribute.AttributeModifier;
import net.minecraft.entity.living.attribute.EntityAttributes;
import net.minecraft.entity.living.mob.MobEntity;

/** Helpers of the D172 scenarios (witches, ocelots, silverfish, cave spiders, spawners, jockeys, leader zombies). */
final class D172 {
    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    /** {@code wfill} as {@link ScenarioZombiedoor#fill}. */
    static void fill(Scenario.Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta);
    }

    static long uuidCounter = 0;

    /**
     * {@code UUID.randomUUID()} makes the max health modifier of a leader zombie random, which would make the golden different
     * on every run: each such modifier is replaced by an equal one with a UUID of this counter (an identity that is as random
     * as the original's from then on). The port replays the recorded values.
     */
    static void pinHealthUuids(Entity e) {
        if (!(e instanceof LivingEntity)) return;
        net.minecraft.entity.living.attribute.EntityAttributeInstance a = ((LivingEntity) e).getAttribute(EntityAttributes.MAX_HEALTH);
        java.util.List<AttributeModifier> l = new java.util.ArrayList<AttributeModifier>();
        for (Object o : a.getModifiers()) l.add((AttributeModifier) o);
        for (AttributeModifier m : l) {
            a.removeModifier(m);
            a.addModifier(new AttributeModifier(new java.util.UUID(0x1720000000000000L + uuidCounter++, 0x1720172017201720L), m.getName(), m.get(), m.getOperation()));
        }
    }

    /** The max health modifiers' UUIDs of a living entity as {@code i:count (l:most l:least)*}. */
    static String healthUuids(Entity e) {
        StringBuilder sb = new StringBuilder();
        int n = 0;
        if (e instanceof LivingEntity) {
            for (Object o : ((LivingEntity) e).getAttribute(EntityAttributes.MAX_HEALTH).getModifiers()) {
                AttributeModifier m = (AttributeModifier) o;
                sb.append(" l:").append(m.getId().getMostSignificantBits()).append(" l:").append(m.getId().getLeastSignificantBits());
                n++;
            }
        }
        return " i:" + n + sb;
    }

    /**
     * A mob of an entity id made at a position and recorded as {@code minit i:tick i:kind d:x d:y d:z f:yaw i:mode i:keep i:nuuid
     * (l:most l:least)*} (the max health modifiers' UUIDs the original drew, which the port replays). mode 0: constructed,
     * {@code initialize(null)}, added when {@code keep}; mode 1: constructed, added, {@code initialize(null)}; mode 2:
     * constructed and added only.
     */
    static MobEntity make(Scenario.Ctx c, int kind, double x, double y, double z, float yaw, int mode, boolean keep) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, yaw, 0.0F);
        if (mode == 1) c.world.addEntity(m);
        if (mode != 2) {
            m.initialize(null);
            pinHealthUuids(m);
        }
        if (mode == 0 && keep) c.world.addEntity(m);
        if (mode == 2) c.world.addEntity(m);
        c.lines.add("minit i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " i:" + mode + " i:" + (keep ? 1 : 0) + healthUuids(m));
        return m;
    }

    /** Whether a mob has a max health modifier (a leader zombie). */
    static boolean leader(MobEntity m) {
        return !((LivingEntity) m).getAttribute(EntityAttributes.MAX_HEALTH).getModifiers().isEmpty();
    }

    /** The player hits the nearest living entity of a class (not removed, health above 0) within {@code reach} blocks. */
    static void hitNearest(Scenario s, Scenario.Ctx c, Class<?> cls, double reach) throws Exception {
        Entity best = null;
        double bd = reach * reach;
        for (Entity e : D157.all(c, cls)) {
            if (e.removed || ((LivingEntity) e).getHealth() <= 0.0F) continue;
            double dx = e.x - c.p.x, dy = e.y - c.p.y, dz = e.z - c.p.z;
            double dd = dx * dx + dy * dy + dz * dz;
            if (dd < bd) {
                bd = dd;
                best = e;
            }
        }
        if (best != null) Scenario.interact(c, best.networkId, 1);
    }

    /** Constructs and initializes zombies until one is a leader, adds that one (recorded: every attempt). */
    static MobEntity leaderZombie(Scenario.Ctx c, double x, double y, double z, float yaw) {
        for (int n = 0; n < 20000; n++) {
            MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(54, c.world);
            m.setPositionAndAngles(x, y, z, yaw, 0.0F);
            m.initialize(null);
            pinHealthUuids(m);
            boolean lead = leader(m);
            if (lead) c.world.addEntity(m);
            c.lines.add("minit i:" + c.i + " i:54 d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " i:0 i:" + (lead ? 1 : 0) + healthUuids(m));
            if (lead) return m;
        }
        throw new RuntimeException("no leader zombie");
    }
}
