package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "golemhalf" (D166, mutation gap D157 golems.rs: the iron golem's along-z test): a pumpkin on an iron column
 * with one iron block beside the lower end on one side only is no golem (the T needs both sides). Night (time of day
 * 13800), the player stands still on a stone platform east of him, cleared above (as in "golembuild"). Blocks are set
 * with flags 3, the pumpkin last, recorded as {@code wfill}: at 5 an iron column with an iron block at z - 1 only and
 * a pumpkin on top (nothing happens), at 10 the same with the iron block at z + 1 only (nothing happens), at 14 a
 * complete iron T along z (an iron golem, the control). 60 ticks.
 */
final class ScenarioGolemhalf extends Scenario {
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
            // an iron column, one iron block at z - 1 beside its lower end: the T is not complete (no golem)
            fill(c, px + 5, py, pz - 3, px + 5, py + 1, pz - 3, 42, 0, 3);
            fill(c, px + 5, py + 1, pz - 4, px + 5, py + 1, pz - 4, 42, 0, 3);
            fill(c, px + 5, py + 2, pz - 3, px + 5, py + 2, pz - 3, 86, 0, 3);
        }
        if (c.i == 10) {
            // the same with the iron block at z + 1
            fill(c, px + 9, py, pz + 3, px + 9, py + 1, pz + 3, 42, 0, 3);
            fill(c, px + 9, py + 1, pz + 4, px + 9, py + 1, pz + 4, 42, 0, 3);
            fill(c, px + 9, py + 2, pz + 3, px + 9, py + 2, pz + 3, 86, 0, 3);
        }
        if (c.i == 14) {
            // the control: a complete T along z
            fill(c, px + 13, py, pz - 1, px + 13, py + 1, pz - 1, 42, 0, 3);
            fill(c, px + 13, py + 1, pz - 2, px + 13, py + 1, pz - 2, 42, 0, 3);
            fill(c, px + 13, py + 1, pz, px + 13, py + 1, pz, 42, 0, 3);
            fill(c, px + 13, py + 2, pz - 1, px + 13, py + 2, pz - 1, 86, 0, 3);
        }
    }
}
