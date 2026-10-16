package oracle;

/**
 * Variant "boatlava" (P16, boats in lava): twelve 3 x 3 patches (x px-8..px+8 step 4, z pz+2, +5, +8), each with a lava or water
 * cell in the middle of a stone floor: a lava source, flowing lava of levels 0..3, a lava source under water (obsidian when it
 * meets it), lava next to water, a lava pool one cell wide (boats wider than it), fire above stone. Two boats on each, at the
 * surface and two blocks up. They take lava damage (4 x 10 each tick: broken on the second), burn (on fire for 15 seconds, the
 * ON_FIRE damage every second) and drop their items. Blocks and entities compared every tick. 160 ticks.
 */
final class ScenarioBoatlava extends EdgeBase {
    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            for (int k = 0; k < 15; k++) {
                int cx = px - 8 + 4 * (k % 5), cz = pz + 2 + 3 * (k / 5);
                switch (k) {
                    case 0:
                    case 1:
                        put(c, cx, py - 1, cz, 11, 0);
                        put(c, cx, py, cz, 11, 0);
                        break;
                    case 2:
                    case 3:
                    case 4:
                        put(c, cx, py, cz, 10, k - 2);
                        break;
                    case 5:
                        put(c, cx, py, cz, 11, 0);
                        put(c, cx, py + 1, cz, 9, 0);
                        break;
                    case 6:
                        put(c, cx, py, cz, 11, 0);
                        put(c, cx + 1, py, cz, 9, 0);
                        break;
                    case 7:
                        put(c, cx, py, cz, 11, 0);
                        put(c, cx - 1, py, cz, 1, 0);
                        put(c, cx + 1, py, cz, 1, 0);
                        break;
                    case 8:
                        put(c, cx, py, cz, 51, 0);
                        break;
                    default:
                        put(c, cx - 1, py, cz - 1, 11, 0);
                        put(c, cx, py, cz - 1, 11, 0);
                        put(c, cx + 1, py, cz - 1, 11, 0);
                        put(c, cx - 1, py, cz, 11, 0);
                        put(c, cx, py, cz, 11, 0);
                        put(c, cx + 1, py, cz, 11, 0);
                        break;
                }
            }
        }
        if (i == 4) {
            for (int k = 0; k < 15; k++) {
                int cx = px - 8 + 4 * (k % 5), cz = pz + 2 + 3 * (k / 5);
                boat(c, cx + 0.5, py + 1.0, cz + 0.5);
                boat(c, cx + 0.5, py + 3.0, cz + 0.5);
            }
        }
        runSched(c);
    }
}
