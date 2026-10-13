package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/** Helpers of the D162 scenarios (potions, splash potions, brewing stands, cauldrons). */
final class PotionUtil {
    /** A stack put in a hotbar / inventory slot directly (the server's state before the tick), recorded as
     * {@code give i:tick i:slot i:id i:count i:meta}. */
    static void give(Scenario.Ctx c, int slot, int id, int count, int meta) {
        c.p.inventory.items[slot] = new ItemStack(id, count, meta);
        c.lines.add("give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + meta);
    }

    /** The slot emptied, recorded as {@code give i:tick i:slot i:-1 i:0 i:0}. */
    static void clear(Scenario.Ctx c, int slot) {
        c.p.inventory.items[slot] = null;
        c.lines.add("give i:" + c.i + " i:" + slot + " i:-1 i:0 i:0");
    }

    /** A right-click on the air with the stack in the selected slot. */
    static void use(Scenario.Ctx c, int id, int count, int meta) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, id, count, meta, 0.0F, 0.0F, 0.0F));
    }

    /** The first spot of a list of (dx, dz) offsets from the player's block that is level with the player's feet, or null. */
    static double[] spot(Scenario.Ctx c, int[][] offsets) {
        int fy = MathHelper.floor(c.p.y);
        for (int[] o : offsets) {
            int bx = MathHelper.floor(c.p.x) + o[0], bz = MathHelper.floor(c.p.z) + o[1];
            if (c.world.getSurfaceHeight(bx, bz) == fy) return new double[]{bx + 0.5, fy, bz + 0.5};
        }
        return null;
    }

    /** A mob of an entity id at the first level spot of the list; recorded by {@link D157#place}. */
    static MobEntity mob(Scenario.Ctx c, int kind, int[][] offsets, float yaw) {
        double[] s = spot(c, offsets);
        if (s == null) throw new IllegalStateException("no level spot for the mob");
        return D157.place(c, kind, s[0], s[1], s[2], yaw);
    }

    /** The static {@code Item.random} (the throw sound's pitch) pinned to a seed, recorded as {@code itemrandom l:seed}. */
    static void pinItemRandom(Scenario.Ctx c, long seed) {
        try {
            java.lang.reflect.Field f = Names.field(net.minecraft.item.Item.class, "random");
            f.setAccessible(true);
            f.set(null, new java.util.Random(seed));
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
        c.lines.add("itemrandom l:" + seed);
    }

    /** The first living entity of a class near the player by network id, or null. */
    static Entity entity(Scenario.Ctx c, int networkId) {
        for (Object o : c.world.entities) {
            if (((Entity) o).networkId == networkId) return (Entity) o;
        }
        return null;
    }

    /** The player's health set between ticks, recorded as {@code health i:tick f:bits}. */
    static void setHealth(Scenario.Ctx c, float hp) {
        c.p.setHealth(hp);
        c.lines.add("health i:" + c.i + " f:" + Integer.toHexString(Float.floatToRawIntBits(hp)));
    }

    /** Blocks, flags 2, recorded as {@code wfill i:tick x0 y0 z0 x1 y1 z1 id meta flags}. */
    static void fill(Scenario.Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:2");
    }
}
