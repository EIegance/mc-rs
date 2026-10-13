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

    /**
     * The modifiers of an attribute are kept in a HashSet of random UUIDs: their order in the saved list is not reproducible.
     * Sorted by name, amount and operation, and numbered (UUIDLeast 0, 1, ..), they are.
     */
    static void normalizeModifiers(net.minecraft.nbt.NbtCompound nb) {
        if (!nb.contains("Attributes")) return;
        net.minecraft.nbt.NbtList attrs = nb.getList("Attributes");
        for (int i = 0; i < attrs.size(); i++) {
            final net.minecraft.nbt.NbtCompound a = (net.minecraft.nbt.NbtCompound) attrs.get(i);
            if (!a.contains("Modifiers")) continue;
            net.minecraft.nbt.NbtList mods = a.getList("Modifiers");
            java.util.List<net.minecraft.nbt.NbtCompound> l = new java.util.ArrayList<net.minecraft.nbt.NbtCompound>();
            for (int j = 0; j < mods.size(); j++) l.add((net.minecraft.nbt.NbtCompound) mods.get(j));
            java.util.Collections.sort(l, new java.util.Comparator<net.minecraft.nbt.NbtCompound>() {
                public int compare(net.minecraft.nbt.NbtCompound x, net.minecraft.nbt.NbtCompound y) {
                    int c = x.getString("Name").compareTo(y.getString("Name"));
                    if (c == 0) c = Double.compare(x.getDouble("Amount"), y.getDouble("Amount"));
                    if (c == 0) c = Integer.compare(x.getInt("Operation"), y.getInt("Operation"));
                    return c;
                }
            });
            net.minecraft.nbt.NbtList out = new net.minecraft.nbt.NbtList("Modifiers");
            for (int k = 0; k < l.size(); k++) {
                net.minecraft.nbt.NbtCompound m = l.get(k);
                m.putLong("UUIDMost", 0L);
                m.putLong("UUIDLeast", (long) k);
                out.addElement(m);
            }
            a.put("Modifiers", out);
        }
    }

    /** {@code entnbt i:phase i:index x:<saved> x:<read back and saved again>} for the entities of the given classes (as {@link EntityNbtProbe}). */
    static void dumpNbt(Scenario.Ctx c, int phase, Class<?>... classes) throws Exception {
        int idx = 0;
        for (Object o : new java.util.ArrayList<Object>(c.world.entities)) {
            boolean wanted = false;
            for (Class<?> k : classes) wanted |= k.isInstance(o);
            if (!wanted) continue;
            Entity e = (Entity) o;
            net.minecraft.nbt.NbtCompound nb = new net.minecraft.nbt.NbtCompound();
            if (e.removed || !e.writeNbt(nb)) continue;
            EntityNbtProbe.zeroUuids(nb);
            normalizeModifiers(nb);
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            net.minecraft.nbt.NbtIo.write(nb, new java.io.DataOutputStream(bo));
            String again = "x:";
            Entity r = net.minecraft.entity.Entities.create(nb, c.world);
            if (r != null) {
                net.minecraft.nbt.NbtCompound nb2 = new net.minecraft.nbt.NbtCompound();
                if (r.writeNbt(nb2)) {
                    EntityNbtProbe.zeroUuids(nb2);
                    normalizeModifiers(nb2);
                    java.io.ByteArrayOutputStream bo2 = new java.io.ByteArrayOutputStream();
                    net.minecraft.nbt.NbtIo.write(nb2, new java.io.DataOutputStream(bo2));
                    again = ServerProbe.hex(bo2.toByteArray());
                }
            }
            c.lines.add("entnbt i:" + phase + " i:" + idx + " " + ServerProbe.hex(bo.toByteArray()) + " " + again);
            idx++;
        }
    }

    /** The golems, zombies and villagers saved at the end of a village scenario. */
    static void dumpAll(Scenario.Ctx c) throws Exception {
        dumpNbt(c, 879, net.minecraft.entity.living.mob.IronGolemEntity.class, net.minecraft.entity.living.mob.SnowGolemEntity.class,
                net.minecraft.entity.living.mob.monster.ZombieEntity.class, net.minecraft.entity.living.mob.passive.VillagerEntity.class);
    }
}
