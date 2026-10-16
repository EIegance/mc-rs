package oracle;

/**
 * Variant "pistpush" (P14, what a piston carries and how far it pushes): (1) push limits: a piston at z = pz-4 with 12 stone blocks
 * and a rail behind them (pushes: the rail breaks) and one at z = pz-2 with 13 stones (cannot push), pulsed at 15, 40 and 65;
 * (2) things carried by a sticky piston's stone block into cactus, fire and lava that stand beside the path: an item, a boat, a pig,
 * a minecart (two columns of five lanes at z = pz+1 .. pz+9, x = px-8 and px+1), each pulsed from tick 12 every 18 ticks for 3 to 5
 * ticks. Blocks and every entity (health, fire, damage) are compared every tick. 200 ticks.
 */
final class ScenarioPistpush extends EdgeBase {
    /** {entity (0 item, 1 boat, 2 pig, 3 cart), hazard block, support block} per lane and column. */
    static final int[][][] LANES = {
        {{0, 81, 12}, {1, 51, 87}},
        {{0, 51, 87}, {2, 51, 87}},
        {{1, 81, 12}, {3, 81, 12}},
        {{2, 81, 12}, {0, 11, 1}},
        {{3, 81, 12}, {1, 11, 1}},
    };

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 6) {
            for (int col = 0; col < 2; col++) {
                int xa = px - 8 + 9 * col;
                for (int k = 0; k < 5; k++) {
                    if (LANES[k][col][0] == 2) D157.place(c, 90, xa + 1.5, py + 1.0, pz + 1 + 2 * k + 0.9, 0.0F);
                }
            }
        }
        begin(c);
        if (i == 2) {
            stage(c);
            for (int col = 0; col < 2; col++) {
                int xa = px - 8 + 9 * col;
                for (int k = 0; k < 5; k++) {
                    int z = pz + 1 + 2 * k;
                    put(c, xa, py, z, 29, 5);
                    put(c, xa + 1, py, z, 1, 0);
                    put(c, xa + 2, py, z + 1, LANES[k][col][2], 0);
                    put(c, xa + 2, py + 1, z + 1, LANES[k][col][1], 0);
                    for (int t = 12 + 3 * k; t < 190; t += 18) {
                        later(t, xa, py + 1, z, 152, 0);
                        later(t + 3 + (k + t / 18) % 3, xa, py + 1, z, 0, 0);
                    }
                }
            }
            // the push limits: 12 stones and a rail / 13 stones, in front of a piston at px-9
            for (int x = px - 8; x <= px + 3; x++) put(c, x, py, pz - 4, 1, 0);
            put(c, px + 4, py, pz - 4, 66, 0);
            put(c, px - 9, py, pz - 4, 33, 5);
            for (int x = px - 8; x <= px + 4; x++) put(c, x, py, pz - 2, 1, 0);
            put(c, px - 9, py, pz - 2, 33, 5);
            for (int t : new int[]{15, 40, 65}) {
                for (int z : new int[]{pz - 4, pz - 2}) {
                    later(t, px - 9, py + 1, z, 152, 0);
                    later(t + 12, px - 9, py + 1, z, 0, 0);
                }
            }
        }
        if (i == 5) {
            for (int col = 0; col < 2; col++) {
                int xa = px - 8 + 9 * col;
                for (int k = 0; k < 5; k++) {
                    int z = pz + 1 + 2 * k;
                    int e = LANES[k][col][0];
                    if (e == 0) itemAt(c, xa + 1.5, py + 1.2, z + 0.9, 280, 1, 0);
                    if (e == 3) cart(c, 0, xa + 1.5, py + 1.0, z + 0.5);
                }
            }
            for (int col = 0; col < 2; col++) {
                int xa = px - 8 + 9 * col;
                for (int k = 0; k < 5; k++) {
                    if (LANES[k][col][0] == 1) boat(c, xa + 1.5, py + 1.0, pz + 1 + 2 * k + 0.5);
                }
            }
        }
        runSched(c);
    }
}
