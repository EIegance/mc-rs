package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "squidflow" (D180): squids in water that flows. At 2 a stone floor (7 x 7), clear air above it and a 2-deep
 * block of flowing-water sources on its west half are set (flags 2, {@code wfill}); the water spreads east over the
 * floor. At 3 four squids are placed in the water near its edge ({@code mobat}). 120 ticks, no natural spawning.
 */
final class ScenarioSquidflow extends Scenario {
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
            fill(c, px + 2, py - 1, pz - 3, px + 8, py - 1, pz + 3, 1);
            fill(c, px + 2, py, pz - 3, px + 8, py + 4, pz + 3, 0);
            fill(c, px + 2, py, pz - 3, px + 4, py + 1, pz + 3, 8);
        }
        if (c.i == 3) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            spawn(c, 94, px + 4.5, py + 0.1, pz + 0.5);
            spawn(c, 94, px + 3.5, py + 0.1, pz - 1.5);
            spawn(c, 94, px + 4.5, py + 0.6, pz + 2.5);
            spawn(c, 94, px + 3.5, py + 0.1, pz + 1.5);
        }
    }
}
