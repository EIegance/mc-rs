package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4blocks" (B4): nether portal blocks (90) in places and shapes vanilla's own portals never have, and what
 * {@code PortalBlock.neighborChanged} does to them. The player stands still; all in the overworld, set with flags 2 (no updates) and
 * triggered later with flags 3:
 * <ul>
 * <li>A, a frame across a chunk border (portal columns at x 271 and 272), the player is not near; at 40 one of its obsidian blocks is
 *     broken (flags 3): the portal blocks go in the order the neighbour updates reach them; a pig stands in a portal cell of it;</li>
 * <li>B, a frame along z in one chunk, with an item and a pig in it (they travel at once when the Nether has no chunk there: they are
 *     lost);</li>
 * <li>C and C', frames at the world's bottom (obsidian at y 0 and 4, portal blocks 1 to 3) and top (251, 252..254, 255);</li>
 * <li>D, a column of five portal blocks on an obsidian block and a column of three without a cap: a stone block set beside them at
 *     30 (flags 3) starts the removals;</li>
 * <li>E, lone portal blocks on stone (flags 3 for one, so its own neighbours notify), two joined at right angles;</li>
 * <li>F, four sections of portal blocks (4096 each): at hard difficulty each random tick of one rolls {@code nextInt(2000) < 3} for a
 *     zombie pigman spawn on the surface below.</li>
 * </ul>
 */
final class ScenarioB4blocks extends ScenarioDims {
    int py;

    void frame(Ctx c, int x0, int y0, int z0, boolean alongX) {
        // bottom y0 obsidian (2 wide), sides y0+1..y0+3, top y0+4, the portal blocks y0+1..y0+3 (2 wide)
        int dx = alongX ? 1 : 0, dz = alongX ? 0 : 1;
        for (int k = -1; k <= 2; k++) {
            put(c, 0, x0 + dx * k, y0, z0 + dz * k, 49, 0, 2);
            put(c, 0, x0 + dx * k, y0 + 4, z0 + dz * k, 49, 0, 2);
        }
        for (int y = 1; y <= 3; y++) {
            put(c, 0, x0 - dx, y0 + y, z0 - dz, 49, 0, 2);
            put(c, 0, x0 + 2 * dx, y0 + y, z0 + 2 * dz, 49, 0, 2);
            for (int k = 0; k <= 1; k++) put(c, 0, x0 + dx * k, y0 + y, z0 + dz * k, 90, 0, 2);
        }
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 2) py = MathHelper.floor(me(c).y);
        if (i == 3) {
            for (int k = 0; k < 3; k++) c.server.worlds[k].difficulty = 3;
            c.lines.add("ddiff i:3 i:3");
        }
        if (i == 4) {
            // a clear stage: stone floor at py - 1, air above (x 268..292, z 192..222)
            fillIn(c, 0, 268, py - 1, 192, 292, py - 1, 222, 1);
            fillIn(c, 0, 268, py, 192, 292, py + 12, 222, 0);
        }
        if (i == 6) {
            // A: across the chunk border x 271 | 272, along x (its cells x0 = 271, 272), z 200
            frame(c, 271, py, 200, true);
            // B: along z at x 277, z 205 / 206
            frame(c, 277, py, 205, false);
            // C: the world's bottom and top (the stage has no floor there: bedrock / air)
            frame(c, 283, 0, 210, true);
            frame(c, 289, 251, 210, true);
            // D: five portal blocks on an obsidian block, and three without a cap
            put(c, 0, 280, py, 196, 49, 0, 2);
            for (int y = 1; y <= 5; y++) put(c, 0, 280, py + y, 196, 90, 0, 2);
            put(c, 0, 282, py, 196, 49, 0, 2);
            for (int y = 1; y <= 3; y++) put(c, 0, 282, py + y, 196, 90, 0, 2);
            // E: lone portal blocks on stone, and two at a right angle
            put(c, 0, 286, py, 196, 90, 0, 2);
            put(c, 0, 288, py, 196, 90, 0, 2);
            put(c, 0, 288, py, 197, 90, 2, 2);
            watch(0, 280, py + 5, 196);
            watch(0, 282, py + 3, 196);
        }
        if (i == 8) {
            // a pig in A's portal and an item and a pig in B's
            ent(c, 0, 90, 272.5, py + 0.1, 200.5, 0, 0, 0, 0);
            ent(c, 0, 90, 277.5, py + 0.1, 205.5, 0, 0, 0, 0);
            ent(c, 0, 1, 277.5, py + 1.1, 206.5, 0, 0, 0, 0);
        }
        if (i == 30) {
            put(c, 0, 281, py + 2, 196, 1, 0, 3);
            put(c, 0, 283, py + 2, 196, 1, 0, 3);
            put(c, 0, 287, py, 196, 1, 0, 3);
        }
        if (i == 40) {
            // one obsidian block of A broken
            put(c, 0, 271, py, 200, 0, 0, 3);
            put(c, 0, 277, py + 4, 205, 0, 0, 3);
        }
        if (i == 50) {
            // the lone portal pair beside stone set with flags 3 (its neighbours are told)
            put(c, 0, 290, py, 196, 90, 0, 3);
        }
        if (i == 60) {
            // F: four sections of portal blocks over the stage (y 96..159), x 296..311, z 200..215
            fillIn(c, 0, 296, 96, 200, 311, 159, 215, 90);
        }
        step(c, 0, 0, true);
    }
}
