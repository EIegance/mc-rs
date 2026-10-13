package oracle;

import net.minecraft.entity.living.attribute.EntityAttributes;
import net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity;
import net.minecraft.item.ItemStack;

/** Helpers of the D167 scenarios (the tame horse's inventory, horse breeding, maps). */
final class D167 {
    /**
     * A horse placed as {@link D157#place} does (not initialized: type 0, variant 0, 53 health, speed 0.225), then set up
     * the way a taming player and a breeder would have: type, variant, tame (owner "probe"), the three attribute bases
     * (negative: kept) and the health (the maximum). Recorded as {@code mobat} and
     * {@code horsemod i:tick i:nid i:type i:variant i:tame d:maxHealth d:speed d:jump}.
     */
    static HorseBaseEntity horse(Scenario.Ctx c, double x, double y, double z, float yaw, int type, int variant, boolean tame, double hp, double speed, double jump) throws Exception {
        HorseBaseEntity h = (HorseBaseEntity) D157.place(c, 100, x, y, z, yaw);
        h.setType(type);
        h.setVariant(variant);
        if (tame) {
            h.setTame(true);
            h.setOwnerName("probe");
        }
        if (hp >= 0) h.getAttribute(EntityAttributes.MAX_HEALTH).setBase(hp);
        if (speed >= 0) h.getAttribute(EntityAttributes.MOVEMENT_SPEED).setBase(speed);
        if (jump >= 0) {
            try {
                java.lang.reflect.Field f = Names.field(HorseBaseEntity.class, "JUMP_STRENGTH_ATTRIBUTE");
                f.setAccessible(true);
                h.getAttribute((net.minecraft.entity.living.attribute.EntityAttribute) f.get(null)).setBase(jump);
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
        }
        if (hp >= 0) h.setHealth(h.getMaxHealth());
        c.lines.add("horsemod i:" + c.i + " i:" + h.networkId + " i:" + type + " i:" + variant + " i:" + (tame ? 1 : 0) + " d:" + D157.d(hp) + " d:" + D157.d(speed) + " d:" + D157.d(jump));
        return h;
    }

    /**
     * The identity hash of the jump strength attribute of every horse that has none recorded yet, as
     * {@code horsehash i:nid i:hash} (the tracker's attribute HashSet iterates in the order of these hashes). A horse made
     * by breeding got its attributes into the set while it was made, so asking later draws no hash of its own.
     */
    static void hashes(Scenario.Ctx c, java.util.Set<Integer> done) throws Exception {
        java.lang.reflect.Field f = Names.field(HorseBaseEntity.class, "JUMP_STRENGTH_ATTRIBUTE");
        f.setAccessible(true);
        Object attr = f.get(null);
        for (net.minecraft.entity.Entity e : D157.all(c, HorseBaseEntity.class)) {
            if (!done.add(e.networkId)) continue;
            c.lines.add("horsehash i:" + e.networkId + " i:" + System.identityHashCode(((HorseBaseEntity) e).getAttribute((net.minecraft.entity.living.attribute.EntityAttribute) attr)));
        }
    }

    static void give(Scenario.Ctx c, int slot, int id, int count) {
        PotionUtil.give(c, slot, id, count, 0);
    }

    static ItemStack stack(int id, int count) {
        return new ItemStack(id, count, 0);
    }
}
