package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "slimewater" (D234, play-test 2: "slime cannot swim"): slimes in a walled pool. At 2 a stone floor (9 x 9), clear air
 * above it, a stone ring three high and its inside filled with still water two deep (flags 2, {@code wfill}); at 3 four slimes are
 * placed on the pool's bottom and two on the floor beside it ({@code mobat}). A slime jumps only from the ground, in water it
 * floats up only while {@code isJumping} (one tick per hop): the original is the oracle for whether it "swims". 200 ticks, no
 * natural spawning.
 */
final class ScenarioSlimewater extends Scenario {
    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void spawn(Ctx c, int kind, double x, double y, double z) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("mobat i:" + c.i + " i:" + kind + " d:" + Long.toHexString(Double.doubleToRawLongBits(x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(y))
                + " d:" + Long.toHexString(Double.doubleToRawLongBits(z)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            fill(c, px + 2, py - 1, pz - 4, px + 10, py - 1, pz + 4, 1);
            fill(c, px + 2, py, pz - 4, px + 10, py + 4, pz + 4, 0);
            fill(c, px + 5, py, pz - 3, px + 9, py + 2, pz + 3, 1);
            fill(c, px + 6, py, pz - 2, px + 8, py + 2, pz + 2, 0);
            fill(c, px + 6, py, pz - 2, px + 8, py + 1, pz + 2, 9);
        }
        if (c.i == 3) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            spawn(c, 55, px + 6.5, py + 0.1, pz - 1.5);
            spawn(c, 55, px + 7.5, py + 0.1, pz + 0.5);
            spawn(c, 55, px + 6.5, py + 0.1, pz + 1.5);
            spawn(c, 55, px + 7.5, py + 0.1, pz - 0.5);
            spawn(c, 55, px + 3.5, py + 0.1, pz - 2.5);
            spawn(c, 55, px + 3.5, py + 0.1, pz + 2.5);
        }
    }
}
