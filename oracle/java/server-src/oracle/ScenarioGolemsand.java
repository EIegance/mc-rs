package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "golemsand" (D166, mutation gaps D157 golems.rs: the neighbour updates of an iron golem's build): sand stands
 * on blocks the golem's build removes (the arms and the pumpkin), so the sand falls when the build updates the
 * neighbours of that block. Night (time of day 13800), the player stands still on a stone platform east of him (as in
 * "golembuild"). Blocks are set with flags 3 and the pumpkin last ({@code wfill}): at 5 an iron T along x with sand on
 * its two arms and above the pumpkin (an iron golem; the sand falls); at 12 the same T at another z with sand on the
 * arm at x - 1 only (an iron golem too). 80 ticks.
 */
final class ScenarioGolemsand extends Scenario {
    int px, py, pz;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(13800L);
            c.lines.add("wtime i:1 l:13800");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px + 2, py, pz - 8, px + 24, py + 6, pz + 8, 0, 0, 2);
            fill(c, px + 2, py - 1, pz - 8, px + 24, py - 1, pz + 8, 1, 0, 2);
        }
        if (c.i == 5) {
            // the T along x at z = pz - 3: the column at px + 5, the arms at px + 4 and px + 6 (y + 1), sand on the arms and
            // above the pumpkin
            fill(c, px + 5, py, pz - 3, px + 5, py + 1, pz - 3, 42, 0, 3);
            fill(c, px + 4, py + 1, pz - 3, px + 4, py + 1, pz - 3, 42, 0, 3);
            fill(c, px + 6, py + 1, pz - 3, px + 6, py + 1, pz - 3, 42, 0, 3);
            fill(c, px + 4, py + 2, pz - 3, px + 4, py + 2, pz - 3, 12, 0, 3);
            fill(c, px + 6, py + 2, pz - 3, px + 6, py + 2, pz - 3, 12, 0, 3);
            fill(c, px + 5, py + 3, pz - 3, px + 5, py + 3, pz - 3, 12, 0, 3);
            fill(c, px + 5, py + 2, pz - 3, px + 5, py + 2, pz - 3, 86, 0, 3);
        }
        if (c.i == 12) {
            // the T along x at z = pz + 3, sand on the arm at x - 1 only
            fill(c, px + 9, py, pz + 3, px + 9, py + 1, pz + 3, 42, 0, 3);
            fill(c, px + 8, py + 1, pz + 3, px + 8, py + 1, pz + 3, 42, 0, 3);
            fill(c, px + 10, py + 1, pz + 3, px + 10, py + 1, pz + 3, 42, 0, 3);
            fill(c, px + 8, py + 2, pz + 3, px + 8, py + 2, pz + 3, 12, 0, 3);
            fill(c, px + 9, py + 2, pz + 3, px + 9, py + 2, pz + 3, 86, 0, 3);
        }
    }
}
