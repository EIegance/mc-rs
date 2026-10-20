package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "np9ray" (NP9): a ray trace through a moving piston block (block 36). A blast's damage to an entity samples a grid of points of the
 * entity's box and ray traces the world from the blast's centre to each ({@code World.getBlockDensity} -> {@code rayTraceBlocks}):
 * {@code MovingBlock.updateShape} then gives the cell the moved block's shape pulled back by the piston's progress.
 *
 * <p>Four cells on a stone floor east of the player, 14 apart: a piston (facing east, metadata 5) at ox with a stone block at ox + 1, a pig
 * at ox + 4.5, and a redstone block put behind the piston at tick b = 70 + 26 k (the piston pushes the stone to ox + 2 and its head moves
 * through ox + 1: two moving blocks, for two or three ticks). A power 4 blast (the world's Random pinned to 35) goes off at (ox - 2.5, py + 0.5,
 * oz + 0.5) at tick b + 1 + k: the rays to the pig cross the piston, the head's moving block and the stone's, at progress 0, 0.5 and 1.
 *
 * <p>Records as {@link ScenarioNp8world}'s: {@code n8exp}, {@code putlate}, {@code mobat}, and the stage's {@code fill}, {@code put}.
 * 190 ticks. The first player stands still.
 */
final class ScenarioNp9ray extends StageBase {
    static final int CASES = 4, FIRST = 70, PERIOD = 26;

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

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 4, py, pz - 4, px + 14 * CASES + 8, py + 8, pz + 12, 0);
            fill(c, px - 4, py - 1, pz - 4, px + 14 * CASES + 8, py - 1, pz + 12, 1);
            for (int k = 0; k < CASES; k++) {
                int x = ox(k), z = oz();
                put(c, x, py, z, 33, 5);
                put(c, x + 1, py, z, 1, 0);
            }
        }
        if (c.i == 8) {
            // the pigs, one in each cell
            for (int k = 0; k < CASES; k++) D157.place(c, 90, ox(k) + 4.5, py, oz() + 0.5, 90.0F);
        }
        for (int k = 0; k < CASES; k++) {
            int b = FIRST + PERIOD * k;
            int x = ox(k), z = oz();
            if (c.i == b) late(c, x - 1, py, z, 152, 0, 3);
            if (c.i == b + 1 + k) {
                ((java.util.Random) ScenarioNp8world.worldRandom(c)).setSeed(35L);
                c.world.explode(null, x - 2.5, py + 0.5, z + 0.5, 4.0F, false, true);
                c.lines.add("n8exp i:" + c.i + " l:35 d:" + hex(x - 2.5) + " d:" + hex(py + 0.5) + " d:" + hex(z + 0.5) + " f:" + hexf(4.0F));
            }
        }
    }
}
