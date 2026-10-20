package oracle;

import net.minecraft.entity.PrimedTntEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "np8world" (NP8, batch B6): tick-order edge cases of the overworld, one cell each on a stone floor east of the player.
 *
 * <ol>
 * <li>Tree bins of an explosion's block set (tick 8): the world's Random is pinned to seed 35 and a power 11.4 blast (the biggest a TNT
 *     minecart makes is 11.5) goes off in clear air at (272.5, 110.5, 207.5). Its HashSet of {@code ChunkPosition}s (11812 of them, hash
 *     {@code x * 8976890 + y * 981131 + z}) has a bucket of 9, which JDK 8 turns into a red-black tree bin whose iteration order differs from
 *     the insertion order; the order is in the explosion packet. (Found by an exhaustive search over seeds and origins within 64 blocks of the
 *     player; no tie break by identity hash is reached: no two positions of a blast share a hash.)</li>
 * <li>A piston moves entities (cells 0 to 3; piston at ox, a stone block at ox + 1 pushed to ox + 2, the entity stands at ox + 2 and is
 *     pushed on into ox + 3): 0 the player into fire (netherrack and fire at ox + 3), 1 the player into a cactus (sand under it; the cactus
 *     is made with flags 2 a tick after the push began, because the moving block next to it would break it), 2 a primed TNT into a cactus,
 *     3 a primed TNT into fire. {@code Entity.move} of the pushed entity meets the cactus ({@code takeDamage(CACTUS, 1)}) or the fire
 *     ({@code takeFireDamage(1)}, then the fire timer).</li>
 * <li>Block entities while the world's block entities tick (cells 4 and 5; piston at ox, a block at ox + 1 pushed to ox + 2): 4 a glass block
 *     arrives under a comparator set (flags 2) over the moving block: its neighbour update breaks the comparator, which removes its block
 *     entity ({@code World.removeBlockEntity} while {@code isTickingBlockEntities}); 5 a stone block arrives between two comparators that
 *     read chests whose block entities were removed (the chunk made them from nothing): {@code getBlockEntity} creates them and
 *     {@code setBlockEntity} puts them on the pending list.</li>
 * </ol>
 *
 * <p>Records: {@code n8exp i:tick l:seed d:x d:y d:z f:power}, {@code n8ptp i:tick d:x d:y d:z f:yaw}, {@code n8tnt i:tick d:x d:y d:z i:fuse},
 * {@code n8rmbe i:tick i:x i:y i:z} (the original's {@code removeBlockEntity} outside the tick), and the stage's {@code fill}, {@code put},
 * {@code putlate}. 250 ticks (the player cases wait until his spawn protection of 60 ticks is over). The first player stands still (no second player).
 */
final class ScenarioNp8world extends StageBase {
    static final int CASES = 6, FIRST = 70, PERIOD = 26;

    boolean secondPlayer() {
        return false;
    }

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void late(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    int ox(int k) {
        return px + 3 + 14 * k;
    }

    int oz() {
        return pz + 6;
    }

    void ptp(Ctx c, double x, double y, double z) {
        c.p.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.lines.add("n8ptp i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + hexf(0.0F));
    }

    void tnt(Ctx c, double x, double y, double z, int fuse) {
        PrimedTntEntity t = new PrimedTntEntity(c.world, x, y, z, null);
        t.fuseTimer = fuse;
        c.world.addEntity(t);
        c.lines.add("n8tnt i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + fuse);
    }

    void rmbe(Ctx c, int x, int y, int z) {
        c.world.removeBlockEntity(x, y, z);
        c.lines.add("n8rmbe i:" + c.i + " i:" + x + " i:" + y + " i:" + z);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // the air over the stage and the stone floor under it
            fill(c, px - 4, py, pz - 4, px + 14 * CASES + 8, py + 8, pz + 12, 0);
            fill(c, px - 4, py - 1, pz - 4, px + 14 * CASES + 8, py - 1, pz + 12, 1);
            // clear air for the blast
            fill(c, 250, 88, 185, 295, 132, 230, 0);
            for (int k = 0; k < CASES; k++) {
                int x = ox(k), z = oz();
                // the piston (facing east), its stone, the redstone block comes later behind it
                put(c, x, py, z, 33, 5);
                if (k == 4) {
                    put(c, x + 1, py, z, 20, 0);
                } else {
                    put(c, x + 1, py, z, 1, 0);
                }
                if (k == 0 || k == 3) {
                    put(c, x + 3, py - 1, z, 87, 0);
                    put(c, x + 3, py, z, 51, 0);
                }
                if (k == 1 || k == 2) {
                    put(c, x + 3, py - 1, z, 12, 0);
                }
                if (k == 5) {
                    // comparators beside the arrival cell, chests behind them
                    put(c, x + 2, py, z + 1, 149, 0);
                    put(c, x + 2, py, z + 2, 54, 2);
                    put(c, x + 2, py, z - 1, 149, 2);
                    put(c, x + 2, py, z - 2, 54, 3);
                }
            }
        }
        if (c.i == 8) {
            ((java.util.Random) worldRandom(c)).setSeed(35L);
            c.world.explode(null, 272.5, 110.5, 207.5, 11.4F, false, true);
            c.lines.add("n8exp i:" + c.i + " l:35 d:" + hex(272.5) + " d:" + hex(110.5) + " d:" + hex(207.5) + " f:" + hexf(11.4F));
        }
        for (int k = 0; k < CASES; k++) {
            int b = FIRST + PERIOD * k;
            int x = ox(k), z = oz();
            if (c.i == b - 1) {
                if (k <= 1) ptp(c, x + 2.5, py, z + 0.5);
                if (k == 5) {
                    rmbe(c, x + 2, py, z + 2);
                    rmbe(c, x + 2, py, z - 2);
                }
            }
            if (c.i == b && (k == 2 || k == 3)) tnt(c, x + 2.5, py, z + 0.5, 400);
            if (c.i == b) late(c, x - 1, py, z, 152, 0, 3);
            if (c.i == b + 1) {
                if (k == 1 || k == 2) late(c, x + 3, py, z, 81, 0, 2);
                if (k == 4) late(c, x + 2, py + 1, z, 149, 0, 2);
            }
            // the player goes back to the middle of the stage after the player cases
            if (c.i == b + 20 && k <= 1) ptp(c, px + 0.5, py, pz + 0.5);
        }
    }

    static Object worldRandom(Ctx c) throws Exception {
        java.lang.reflect.Field f = Names.field(net.minecraft.world.World.class, "random");
        f.setAccessible(true);
        return f.get(c.world);
    }
}
