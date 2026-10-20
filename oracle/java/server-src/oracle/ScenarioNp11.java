package oracle;

import net.minecraft.entity.projectile.ArrowEntity;
import net.minecraft.entity.projectile.EggEntity;
import net.minecraft.entity.projectile.SnowballEntity;
import net.minecraft.entity.projectile.ThrownEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "np11" (NP11, T10b's follow-up): an arrow, a snowball and an egg fly through a moving piston block (block 36). The
 * path of a projectile is a {@code World.rayTrace} (its block hit) and {@code getCollisionShape} of the cell (the arrow's
 * {@code ignoreBlocksWithoutCollision} trace): {@code MovingBlock.updateShape} / {@code getCollisionShape} with the moved block and
 * the piston's progress (NP9 ported the blast's ray; this is the projectile's).
 *
 * <p>Four cells on a stone floor east of the player, 14 apart: a piston (facing east, metadata 5) at ox with a block at ox + 1 (stone, cobblestone, sand, wool, TNT, a chest, a pumpkin, glass: MOVED),
 * and a redstone block put behind the piston at tick b = 70 + 26 k (the piston pushes the stone to ox + 2, its head moves through
 * ox + 1: two moving blocks, for two or three ticks). In each cell six projectiles are shot from (ox + d, py + 0.5, oz + 3) straight
 * along -z at ticks b - 4 .. b + 2 (they reach the cell two or three ticks later): an arrow ({@code arrowat} record), a snowball and an egg ({@code n11throw} records; kind 11
 * snowball, 7 egg), at the x offsets 1.5, 2.5, 1.2, 2.8, 1.8, 2.2, 2.0 (the head's cell, the stone's, and the gaps between them).
 *
 * <p>Records as the other stage scenarios' ({@code put}, {@code fill}, {@code putlate}), plus {@code arrowat} and
 * {@code n11throw i:tick i:kind d:x d:y d:z d:dx d:dy d:dz f:min f:scale}. 265 ticks. The first player stands still.
 */
final class ScenarioNp11 extends StageBase {
    static final int[] MOVED = {1, 4, 12, 35, 46, 54, 86, 20};
    static final int CASES = MOVED.length, FIRST = 70, PERIOD = 26;
    static final double[] OFFSET = {1.5, 2.5, 1.2, 2.8, 1.8, 2.2, 2.0};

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

    /** Shot {@code s} of case {@code k}: an arrow (s % 3 == 0), a snowball (1) or an egg (2), straight along -z. */
    void shoot(Ctx c, int k, int s) {
        double x = ox(k) + OFFSET[s], y = py + 0.5, z = oz() + 3.0;
        if (s % 3 == 0) {
            ArrowEntity a = new ArrowEntity(c.world, x, y, z);
            a.dispense(0.0, 0.0, -1.0, 1.5F, 1.0F);
            c.world.addEntity(a);
            c.lines.add("arrowat i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(0.0) + " d:" + hex(0.0) + " d:" + hex(-1.0)
                    + " f:" + hexf(1.5F) + " f:" + hexf(1.0F));
            return;
        }
        int kind = s % 3 == 1 ? 11 : 7;
        ThrownEntity t = kind == 11 ? new SnowballEntity(c.world, x, y, z) : new EggEntity(c.world, x, y, z);
        t.dispense(0.0, 0.0, -1.0, 1.5F, 1.0F);
        c.world.addEntity(t);
        c.lines.add("n11throw i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(0.0) + " d:" + hex(0.0)
                + " d:" + hex(-1.0) + " f:" + hexf(1.5F) + " f:" + hexf(1.0F));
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
                put(c, x + 1, py, z, MOVED[k], 0);
            }
        }
        for (int k = 0; k < CASES; k++) {
            int b = FIRST + PERIOD * k;
            int x = ox(k), z = oz();
            if (c.i == b) late(c, x - 1, py, z, 152, 0, 3);
            for (int s = 0; s < OFFSET.length; s++) {
                if (c.i == b - 4 + s) shoot(c, k, s);
            }
        }
    }
}
