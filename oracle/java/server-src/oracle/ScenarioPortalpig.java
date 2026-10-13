package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "portalpig" (D156): zombie pigmen made by nether portals. 16 whole sections (two chunks, 8 sections high, aligned to the
 * chunk grid, two chunks east of the player) are filled with portal blocks, set without neighbour updates, over a stone floor;
 * every random tick of such a block draws {@code nextInt(2000)} and below the difficulty (1) a pigman appears on the floor
 * below it. Blocks set are recorded as {@code fill i:tick x0 y0 z0 x1 y1 z1 i:id} (flags 2).
 */
final class ScenarioPortalpig extends Scenario {
    boolean secondPlayer() {
        return false;
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            int x0 = ((px >> 4) + 2) * 16, z0 = (pz >> 4) * 16, y0 = ((py >> 4) + 1) * 16;
            fill(c, x0 - 1, y0 - 1, z0 - 1, x0 + 32, y0 - 1, z0 + 16, 1);
            fill(c, x0 - 1, y0, z0 - 1, x0 + 32, y0 + 129, z0 + 16, 0);
            fill(c, x0, y0, z0, x0 + 31, y0 + 127, z0 + 15, 90);
        }
    }
}
