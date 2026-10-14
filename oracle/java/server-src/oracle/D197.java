package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.item.ItemStack;

/**
 * Helpers of the D197 scenarios (protection enchantments, thorns on mob victims and from arrows, named stacks in a mob's hand,
 * a nether star in an explosion). Records:
 * <ul>
 * <li>{@code enchrandom l:seed}: the static {@code EnchantmentHelper.RANDOM} re-seeded (it is {@code new Random()});</li>
 * <li>{@code m197 i:tick i:kind d:x d:y d:z f:yaw i:n (i:slot i:id i:damage i:ne (i:ench i:level){ne} i:named [u:name]){n}}: a mob
 * (not initialized) with equipment, added;</li>
 * <li>{@code ctnt i:tick d:x d:y d:z i:fuse [i:lit]}: a primed TNT without an igniter (lit 0) or lit by the player; {@code citem i:tick d:x d:y d:z i:id i:count
 * i:damage}: an item entity.</li>
 * </ul>
 */
final class D197 {
    /** One piece of a mob's equipment. */
    static final class Piece {
        final int slot, id, damage;
        final java.util.List<int[]> ench = new java.util.ArrayList<int[]>();
        String name;

        Piece(int slot, int id, int damage) {
            this.slot = slot;
            this.id = id;
            this.damage = damage;
        }

        Piece e(int enchantment, int level) {
            ench.add(new int[]{enchantment, level});
            return this;
        }

        Piece named(String n) {
            name = n;
            return this;
        }
    }

    static Piece piece(int slot, int id, int damage) {
        return new Piece(slot, id, damage);
    }

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    /** {@code EnchantmentHelper.RANDOM} (private static final, {@code new Random()}) seeded. */
    static void pinEnchantRandom(Scenario.Ctx c, long seed) {
        try {
            java.lang.reflect.Field f = Names.field(net.minecraft.enchantment.EnchantmentHelper.class, "RANDOM");
            f.setAccessible(true);
            ((java.util.Random) f.get(null)).setSeed(seed);
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
        c.lines.add("enchrandom l:" + seed);
    }

    static String hex(String name) {
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < name.length(); k++) u.append(String.format("%04x", (int) name.charAt(k)));
        return u.toString();
    }

    /** A mob of an entity id with equipment, added (not initialized). */
    static MobEntity mob(Scenario.Ctx c, int kind, double x, double y, double z, float yaw, Piece... pieces) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, yaw, 0.0F);
        StringBuilder sb = new StringBuilder("m197 i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " i:" + pieces.length);
        for (Piece p : pieces) {
            ItemStack s = new ItemStack(p.id, 1, p.damage);
            sb.append(" i:").append(p.slot).append(" i:").append(p.id).append(" i:").append(p.damage).append(" i:").append(p.ench.size());
            for (int[] e : p.ench) {
                s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[e[0]], e[1]);
                sb.append(" i:").append(e[0]).append(" i:").append(e[1]);
            }
            if (p.name != null) {
                s.setName(p.name);
                sb.append(" i:1 ").append(hex(p.name));
            } else {
                sb.append(" i:0");
            }
            m.setEquipment(p.slot, s);
        }
        c.world.addEntity(m);
        c.lines.add(sb.toString());
        return m;
    }

    /** A primed TNT lit by nobody. */
    static void tnt(Scenario.Ctx c, double x, double y, double z, int fuse) {
        tnt(c, x, y, z, fuse, false);
    }

    /** A primed TNT, lit by the player ({@code lit}: the explosion's source is a player) or by nobody. */
    static void tnt(Scenario.Ctx c, double x, double y, double z, int fuse, boolean lit) {
        net.minecraft.entity.PrimedTntEntity t = new net.minecraft.entity.PrimedTntEntity(c.world, x, y, z, lit ? c.p : null);
        t.fuseTimer = fuse;
        c.world.addEntity(t);
        c.lines.add("ctnt i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:" + fuse + " i:" + (lit ? 1 : 0));
    }

    /** An item entity dropped into the world. */
    static void item(Scenario.Ctx c, double x, double y, double z, int id, int count, int damage) {
        c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, x, y, z, new ItemStack(id, count, damage)));
        c.lines.add("citem i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:" + id + " i:" + count + " i:" + damage);
    }

    /** One block set between ticks (flags 2), recorded as {@code putlate i:tick i:x i:y i:z i:id i:meta}. */
    static void putLate(Scenario.Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }
}
