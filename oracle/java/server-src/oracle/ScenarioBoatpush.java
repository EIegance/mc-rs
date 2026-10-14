package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "boatpush" (D186): two boats on still water, overlapping by 0.6 blocks in x, so each pushes the other
 * ({@code BoatEntity.tick}: {@code var18.push(this)} for every other boat in the box grown by 0.2). At 2 a stone floor
 * is set one block down, a stone rim (the water's level) and still water inside a 5 x 5 pool, and air above, all east of
 * the player ({@code wfill}). The first boat is put at x + 4.0 and the second at x + 4.6 ({@code boatat}, both at the
 * water's surface + 1). Nothing rides them: the player stands still. Recorded for 60 ticks, no natural spawning.
 */
final class ScenarioBoatpush extends Scenario {
    int px, py, pz;

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void boat(Ctx c, double bx, double by, double bz) {
        c.world.addEntity(new net.minecraft.entity.vehicle.BoatEntity(c.world, bx, by, bz));
        c.lines.add("boatat i:" + c.i + " d:" + hex(bx) + " d:" + hex(by) + " d:" + hex(bz));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px + 1, py - 1, pz - 3, px + 7, py - 1, pz + 3, 1);
            fill(c, px + 1, py, pz - 3, px + 7, py, pz + 3, 1);
            fill(c, px + 2, py, pz - 2, px + 6, py, pz + 2, 9);
            fill(c, px + 1, py + 1, pz - 3, px + 7, py + 3, pz + 3, 0);
            double by = py + 1.0;
            boat(c, px + 4.0, by, pz + 0.5);
            boat(c, px + 4.6, by, pz + 0.5);
        }
    }
}
