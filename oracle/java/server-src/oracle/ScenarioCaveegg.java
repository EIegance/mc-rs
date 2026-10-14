package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "caveegg" (D186): spawn eggs used on a block. At 2 a stone floor (one block down, x - 4 .. + 8, z - 4 .. + 4)
 * with clear air above it is set east of the player ({@code wfill}). The player uses an egg on the floor's top face
 * ({@code give} then the use packet, as ScenarioUseitems): damage 59 (a cave spider) at (+2, -2) on tick 3, 60 (a
 * silverfish) at (+5, 0) on tick 5 for contrast, and 50 (a creeper) at (+7, +3) on tick 30, far from the others: a
 * creeper within three blocks of the player primes and explodes, and an explosion that hurts a mob is not ported yet
 * (explosion.rs), so its egg is used late and far away. The static {@code Item.random}
 * is pinned to seed 171 at tick 1 ({@code itemrandom}), as every probe that gives items (D64). 40 ticks, no natural
 * spawning; the second player joins at 40.
 */
final class ScenarioCaveegg extends Scenario {
    int px, py, pz;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    /** The egg in slot 0 (recorded as {@code give}) and the use of it on the floor's top face at (dx, dz). */
    void egg(Ctx c, int meta, int dx, int dz) throws Exception {
        PotionUtil.give(c, 0, 383, 1, meta);
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + dx, py - 1, pz + dz, 1, 383, 1, meta, 0.5F, 1.0F, 0.5F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        // the eggs are items and the server's sounds may draw Item.random: pinned (D64)
        if (c.i == 1) PotionUtil.pinItemRandom(c, 171);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 4, py - 1, pz - 4, px + 8, py - 1, pz + 4, 1);
            fill(c, px - 4, py, pz - 4, px + 8, py + 3, pz + 4, 0);
        }
        if (c.i == 3) egg(c, 59, 2, -2);
        if (c.i == 5) egg(c, 60, 5, 0);
        if (c.i == 30) egg(c, 50, 7, 3);
    }
}
