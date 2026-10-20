package oracle;

/**
 * Variant "pistbe" (COV3b, pistons and block entities): (1) 20 lanes of pistons at y = py, each next to one block entity block
 * (chest, trapped chest, furnace, dispenser, hopper, dropper, sign, skull, comparator, daylight detector, note block, jukebox,
 * enchanting table, ender chest, command block, brewing stand, beacon, mob spawner, lit furnace, end portal): column 0 a piston
 * facing the block, column 1 a sticky piston extended into air, the block set in front of its head and then pulled (it cannot be),
 * column 2 a stone block between the piston and the block, column 3 the block between the piston and a stone block; pulsed by a
 * redstone block above each piston (lanes 3 apart, so the quasi-connectivity of one lane never reaches the next); (2) five pistons
 * at y = py + 3 powered from the five places only "quasi-connectivity" reaches (two above, beside the cell above); (3) three
 * sticky pistons toggled every tick from tick 96 (a stone block pushed and pulled back) with a primed TNT each, fuses
 * 100 / 101 / 102, so the explosions meet a moving block in some phase ({@code MovingBlock.dropItems} through the explosion's
 * drops); (4) the chunks of the area saved ({@code bechunk}) at ticks 60 and 140. Blocks of the box (x px-9 .. px+30), every entity
 * and the packets are compared every tick. 150 ticks.
 */
final class ScenarioPistbe extends EdgeBase {
    /** {id, metadata} of the block entity blocks, 5 per column. */
    static final int[][] BE = {
        {54, 2}, {146, 2}, {61, 2}, {23, 2}, {154, 0},
        {158, 3}, {63, 4}, {144, 1}, {149, 0}, {151, 0},
        {25, 0}, {84, 0}, {116, 0}, {130, 2}, {137, 0},
        {117, 0}, {138, 0}, {52, 0}, {62, 2}, {119, 0},
    };
    static final int[] ZS = {-4, -1, 2, 5, 8};
    static final int[] CLOCK_X = {13, 20, 27};

    /** The box is wider than EdgeBase's: the clocks stand to the east. */
    void box(Ctx c) {
        px = net.minecraft.util.math.MathHelper.floor(c.p.x);
        py = net.minecraft.util.math.MathHelper.floor(c.p.y);
        pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
        bx0 = px - 9;
        bx1 = px + 30;
        by0 = py - 2;
        by1 = py + 7;
        bz0 = pz - 5;
        bz1 = pz + 10;
        bw = bx1 - bx0 + 1;
        bh = by1 - by0 + 1;
        bd = bz1 - bz0 + 1;
        prev = new int[bw * bh * bd];
        snapshot(c, false);
        c.lines.add("cbox i:" + bx0 + " i:" + by0 + " i:" + bz0 + " i:" + bx1 + " i:" + by1 + " i:" + bz1);
    }

    void saveArea(Ctx c) throws Exception {
        for (int cx = (px - 9) >> 4; cx <= (px + 30) >> 4; cx++) {
            for (int cz = (pz - 5) >> 4; cz <= (pz + 10) >> 4; cz++) saveChunk(c, cx, cz);
        }
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            // the east part of the stage (the clocks)
            fill(c, px + 9, py, pz - 4, px + 33, py + 6, pz + 9, 0);
            fill(c, px + 9, py - 1, pz - 4, px + 33, py - 1, pz + 9, 1);
            for (int col = 0; col < 4; col++) {
                int xa = px - 8 + 4 * col;
                for (int k = 0; k < 5; k++) {
                    int z = pz + ZS[k];
                    int[] be = BE[col * 5 + k];
                    int t0 = 12 + 3 * k + col;
                    if (col == 1) {
                        // a sticky piston: extended into air, the block set in front of the head, then pulled
                        put(c, xa, py, z, 29, 5);
                        later(t0, xa, py + 1, z, 152, 0);
                        later(t0 + 3, xa + 2, py, z, be[0], be[1]);
                        later(t0 + 7, xa, py + 1, z, 0, 0);
                        later(t0 + 52, xa, py + 1, z, 152, 0);
                        later(t0 + 59, xa, py + 1, z, 0, 0);
                    } else {
                        put(c, xa, py, z, 33, 5);
                        if (col == 0) {
                            put(c, xa + 1, py, z, be[0], be[1]);
                        } else if (col == 2) {
                            put(c, xa + 1, py, z, 1, 0);
                            put(c, xa + 2, py, z, be[0], be[1]);
                        } else {
                            put(c, xa + 1, py, z, be[0], be[1]);
                            put(c, xa + 2, py, z, 1, 0);
                        }
                        later(t0, xa, py + 1, z, 152, 0);
                        later(t0 + 6, xa, py + 1, z, 0, 0);
                        later(t0 + 50, xa, py + 1, z, 152, 0);
                        later(t0 + 58, xa, py + 1, z, 0, 0);
                    }
                }
            }
            // the pistons powered from where only quasi-connectivity looks
            int[][] src = {{0, 1, 0}, {0, 2, 0}, {0, 1, -1}, {-1, 1, 0}, {1, 1, 0}};
            for (int k = 0; k < 5; k++) {
                int xa = px - 8, y = py + 3, z = pz + ZS[k];
                put(c, xa, y, z, k % 2 == 0 ? 33 : 29, 5);
                put(c, xa + 1, y, z, 1, 0);
                later(20 + 4 * k, xa + src[k][0], y + src[k][1], z + src[k][2], 152, 0);
                later(26 + 4 * k, xa + src[k][0], y + src[k][1], z + src[k][2], 0, 0);
            }
            // the sticky pistons toggled every tick from 96 on (a stone block pushed and pulled back; moving blocks all the time)
            for (int k = 0; k < 3; k++) {
                int cx = px + CLOCK_X[k];
                put(c, cx, py, pz + 3, 29, 5);
                put(c, cx + 1, py, pz + 3, 1, 0);
                for (int t = 96 + k; t <= 116; t += 2) {
                    later(t, cx, py + 1, pz + 3, 152, 0);
                    later(t + 1, cx, py + 1, pz + 3, 0, 0);
                }
            }
        }
        if (i == 5) {
            for (int k = 0; k < 3; k++) D197.tnt(c, px + CLOCK_X[k] - 2.5, py + 0.5, pz + 3.5, 100 + k);
        }
        if (i == 60 || i == 140) saveArea(c);
        runSched(c);
    }
}
