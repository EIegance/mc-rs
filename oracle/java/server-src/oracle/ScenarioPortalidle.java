package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "portalidle" (parity-read-tick-order rows 1 and 2): what an entity that changes dimension does to the two worlds' idle
 * counters and to the order the statics are taken in. The player makes the {@link ScenarioPortal} journey and then stands in the
 * Nether for the rest of the run: the overworld has nobody in it, so after 1200 ticks {@code ServerWorld.tickEntities} stops
 * ticking its entities (and block entities). At 1260 ticks after the arrival, in the Nether:
 * <ul>
 * <li>four torches (on the floor under the player) and an item at rest in the lowest portal block near the player (recorded as
 * {@code nitem i:tick d:x d:y d:z i:id i:count i:damage}), then four falling sand blocks (recorded as {@code nsand i:tick d:x d:y
 * d:z i:block i:meta}) above the torches, at heights that make them land one in each of the next four ticks. A sand block that lands
 * on a torch cannot be placed and drops an item: a new entity (network id, Random, three {@code Math.random()}) made in the middle of
 * the Nether's entity loop, after the item's portal touch.</li>
 * </ul>
 * The item touches the portal in its first tick and changes dimension in the next ({@code Entity.changeDimension}): its copy is made at
 * that moment (the entity ids and Randoms the sand's drop takes come after it), and both worlds' idle counters are reset, so the copy
 * ticks in the overworld (recorded as {@code estate}) for the 100 ticks after. {@code mrand} records the Math.random() stream and the
 * count of Randoms made.
 */
final class ScenarioPortalidle extends ScenarioNether {
    java.lang.reflect.Field fMathSeed, fEntityRandoms;
    long lastMath = Long.MIN_VALUE, lastEr = Long.MIN_VALUE;

    /** Ticks after the arrival the items are made at. */
    static final int AT = 1260;

    void before(Ctx c) throws Exception {
        if (c.i > 1) {
            // the JVM-wide randoms after the tick before (when they changed)
            if (fMathSeed == null) {
                fMathSeed = java.util.Random.class.getDeclaredField("seed");
                fMathSeed.setAccessible(true);
                fEntityRandoms = java.util.Random.class.getField("oracleEntityRandoms");
            }
            long ms = ((java.util.concurrent.atomic.AtomicLong) fMathSeed.get(ServerProbe.mathRandom())).get();
            long er = fEntityRandoms.getLong(null);
            if (ms != lastMath || er != lastEr) {
                lastMath = ms;
                lastEr = er;
                c.lines.add("mrand i:" + (c.i - 1) + " l:" + ms + " l:" + er);
            }
        }
        super.before(c);
    }

    /** An item at rest in the lowest portal block within 12 blocks of the player, in the Nether. */
    void makeItem(Ctx c) {
        net.minecraft.server.world.ServerWorld nw = c.server.worlds[1];
        int bx = MathHelper.floor(c.p.x), bz = MathHelper.floor(c.p.z);
        for (int y = 0; y < 128; y++)
            for (int dx = -12; dx <= 12; dx++)
                for (int dz = -12; dz <= 12; dz++) {
                    if (nw.getBlock(bx + dx, y, bz + dz) != 90) continue;
                    double x = bx + dx + 0.5, py2 = y + 0.1, z = bz + dz + 0.5;
                    net.minecraft.entity.ItemEntity item = new net.minecraft.entity.ItemEntity(nw, x, py2, z, new ItemStack(4, 3, 0));
                    nw.addEntity(item);
                    c.lines.add("nitem i:" + c.i + " d:" + d(x) + " d:" + d(py2) + " d:" + d(z) + " i:4 i:3 i:0");
                    return;
                }
        throw new IllegalStateException("no portal block near the player");
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 30) {
            // a floor under the player (else he is kicked for floating after 80 ticks)
            int bx = MathHelper.floor(c.p.x), by = MathHelper.floor(c.p.y), bz = MathHelper.floor(c.p.z);
            nfill(c, bx - 2, by - 1, bz - 2, bx + 2, by - 1, bz + 2, 87);
        }
        if (since == AT) {
            int bx = MathHelper.floor(c.p.x), by = MathHelper.floor(c.p.y), bz = MathHelper.floor(c.p.z);
            // the torches, one block further from the portal than the player, on the floor
            int[] tx = new int[4], tz = new int[4];
            for (int k = 0; k < 4; k++) {
                tx[k] = bx + MathHelper.floor(offX(1, k - 2));
                tz[k] = bz + MathHelper.floor(offZ(1, k - 2));
                nsetb(c, tx[k], by, tz[k], 50, 5, 2);
            }
            makeItem(c);
            // the sand: the bottom of a block is 0.49 under its centre; it falls 0.04, 0.1192, 0.2368 ... in its first ticks
            double[] gap = {0.08, 0.03, 0.2, 0.35};
            for (int k = 0; k < 4; k++) {
                double x = tx[k] + 0.5, y = by + gap[k] + 0.49, z = tz[k] + 0.5;
                net.minecraft.entity.FallingBlockEntity sand = new net.minecraft.entity.FallingBlockEntity(c.server.worlds[1], x, y, z, 12, 0);
                c.server.worlds[1].addEntity(sand);
                c.lines.add("nsand i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:12 i:0");
            }
        }
    }
}
