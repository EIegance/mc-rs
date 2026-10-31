package oracle;

/**
 * Variant "wplates" (parity, user playtest v0.6.25): weighted pressure plates (light = gold 147, weight 64; heavy = iron 148, weight 640 in
 * 1.6.4; {@code WeightedPressurePlateBlock.calculateOutputSignal}: ONLY item entities count, each by its stack size). The stage (EdgeBase,
 * stone floor, air) has, on lamps (a redstone lamp 123 under every plate, so the plate's direct power shows as 123 -> 124 in the block
 * deltas):
 * <ul>
 * <li>z +2: seven light plates (x +1..+7), tick 10: stone stacks of 1, 2, 10, 32, 63, 64 and two 64-stacks dropped on them;</li>
 * <li>z +5: seven heavy plates, tick 10: 1 item, one 64-stack, 5, 9, 10 and 11 stacks of 64 and a stack of 63 (plate 3 gets one more 63);</li>
 * <li>z 0: a light plate at +2 and a heavy plate at +4 that the client walks onto and off again (a player counts for nothing);</li>
 * <li>tick 150: 64 more items on the first light plate and a stack of 20 on the first heavy one (a plate already pressed re-counts).</li>
 * </ul>
 * The blocks (cdelta), the item entities' state, the player and the packets are compared. 260 ticks.
 */
final class ScenarioWplates extends EdgeBase {
    double sx, sy, sz;

    void to(Ctx c, double x) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(x, sy, sy + 1.62, sz, c.p.yaw, c.p.pitch, true));
    }

    void drop(Ctx c, int x, int z, int count, int stacks) {
        for (int s = 0; s < stacks; s++) itemAt(c, x + 0.5, py + 1.2, z + 0.5, 1, count, 0);
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            sx = c.p.x;
            sy = c.p.y;
            sz = c.p.z;
            for (int k = 1; k <= 7; k++) {
                cartPut(c, px + k, py - 1, pz + 2, 123, 0, 3);
                cartPut(c, px + k, py - 1, pz + 5, 123, 0, 3);
                cartPut(c, px + k, py, pz + 2, 147, 0, 3);
                cartPut(c, px + k, py, pz + 5, 148, 0, 3);
            }
            cartPut(c, px + 2, py - 1, pz, 123, 0, 3);
            cartPut(c, px + 4, py - 1, pz, 123, 0, 3);
            cartPut(c, px + 2, py, pz, 147, 0, 3);
            cartPut(c, px + 4, py, pz, 148, 0, 3);
        }
        if (i == 10) {
            int[][] light = {{1, 1}, {2, 1}, {10, 1}, {32, 1}, {63, 1}, {64, 1}, {64, 2}};
            for (int k = 0; k < 7; k++) drop(c, px + 1 + k, pz + 2, light[k][0], light[k][1]);
            int[][] heavy = {{1, 1}, {64, 1}, {64, 5}, {64, 9}, {64, 10}, {64, 11}, {63, 1}};
            for (int k = 0; k < 7; k++) drop(c, px + 1 + k, pz + 5, heavy[k][0], heavy[k][1]);
            drop(c, px + 4, pz + 5, 63, 1);
        }
        if (i == 150) {
            drop(c, px + 1, pz + 2, 64, 1);
            drop(c, px + 1, pz + 5, 20, 1);
        }
        double[][] legs = {{20, 2.5}, {60, 3.5}, {90, 4.5}, {130, 5.5}, {170, 0.5}};
        double from = 0.0;
        for (double[] leg : legs) {
            int t1 = (int) leg[0];
            if (i >= t1 && i < t1 + (int) Math.ceil(Math.abs(leg[1] - from) / 0.25)) {
                int s = i - t1 + 1;
                double dir = leg[1] >= from ? 1.0 : -1.0;
                to(c, sx + from + dir * 0.25 * s);
            }
            from = leg[1];
        }
        runSched(c);
    }
}
