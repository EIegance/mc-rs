package oracle;

/**
 * Variant "boatsurf" (P16, boats on every kind of surface): fifteen 3 x 3 patches (five columns x three rows, x px-8..px+8 step 4,
 * z pz+2, +5, +8), each a one-block platform of a different block over the stone floor, with two empty boats put on it 0.5 apart
 * (they push each other off the platform, where they fall to the floor), at y = platform top (as the boat item does). The
 * blocks of the box and every entity's state are compared every tick ({@link EdgeBase}). Platform lists: this class (solid and
 * partial blocks), {@code boatsurf2} (liquids and block entities) and {@code boatsurf3} (small things). 200 ticks.
 */
class ScenarioBoatsurf extends EdgeBase {
    /** {id, meta} per patch; ids >= 1000 are the special cases of {@link #special}. */
    int[][] surfaces() {
        return new int[][]{
            {1, 0}, {79, 0}, {88, 0}, {44, 0}, {44, 8}, {53, 0}, {20, 0}, {30, 0}, {96, 0}, {85, 0}, {60, 7}, {81, 0}, {171, 0}, {54, 2}, {53, 6},
        };
    }

    int ticks() {
        return 200;
    }

    void special(Ctx c, int cx, int cz, int kind) {
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            int[][] s = surfaces();
            for (int k = 0; k < s.length; k++) {
                int cx = px - 8 + 4 * (k % 5), cz = pz + 2 + 3 * (k / 5);
                if (s[k][0] >= 1000) special(c, cx, cz, s[k][0]);
                else put(c, cx, py, cz, s[k][0], s[k][1]);
            }
        }
        if (i == 4) {
            int[][] s = surfaces();
            for (int k = 0; k < s.length; k++) {
                int cx = px - 8 + 4 * (k % 5), cz = pz + 2 + 3 * (k / 5);
                double top = py + 1.0 + (s[k][0] == 111 || s[k][0] >= 1100 ? 1.0 : 0.0);
                boat(c, cx + 0.3, top, cz + 0.5);
                boat(c, cx + 0.8, top, cz + 0.5);
            }
        }
        runSched(c);
    }
}

/** Variant "boatsurf2": liquids, a lily pad and the blocks with block entities. */
final class ScenarioBoatsurf2 extends ScenarioBoatsurf {
    int[][] surfaces() {
        return new int[][]{
            {1009, 0}, {1008, 0}, {1111, 0}, {33, 1}, {1029, 0}, {26, 0}, {118, 0}, {117, 0}, {116, 0}, {120, 0}, {154, 0}, {151, 0}, {145, 0}, {92, 0}, {139, 0},
        };
    }

    void special(Ctx c, int cx, int cz, int kind) {
        switch (kind) {
            case 1009: // still water one deep over stone
                put(c, cx, py, cz, 9, 0);
                break;
            case 1008: // flowing water, level 0 (a source-like flowing cell)
                put(c, cx, py, cz, 8, 0);
                break;
            case 1111: // water and a lily pad on it
                put(c, cx, py, cz, 9, 0);
                put(c, cx, py + 1, cz, 111, 0);
                break;
            case 1029: // a sticky piston with its head out (facing east): base at cx - 1, head at cx
                put(c, cx - 1, py, cz, 29, 5 | 8);
                put(c, cx, py, cz, 34, 5 | 8);
                break;
            default:
        }
    }
}

/** Variant "boatsurf3": the small things. */
final class ScenarioBoatsurf3 extends ScenarioBoatsurf {
    int[][] surfaces() {
        return new int[][]{
            {140, 0}, {65, 2}, {113, 0}, {107, 0}, {80, 0}, {110, 0}, {66, 0}, {55, 0}, {50, 5}, {77, 1}, {70, 0}, {72, 0}, {144, 1}, {34, 1}, {2, 0},
        };
    }

    void special(Ctx c, int cx, int cz, int kind) {
    }
}
