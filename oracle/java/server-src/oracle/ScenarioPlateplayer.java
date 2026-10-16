package oracle;

/**
 * Variant "plateplayer" (P20): a player walking over pressure plates and a tripwire. {@code PressurePlateBlock.calculateOutputSignal}: a stone
 * plate (MOBS) is pressed by a living entity - the player is one - and a wooden plate (EVERYTHING) by any entity that cannot avoid traps; the
 * tripwire by any entity that cannot avoid traps. The stage (EdgeBase: a stone floor, air px-8..px+8) has a stone plate at +2, a wooden plate at +4
 * and a tripwire at +6 east of the player; the client walks east in steps of a quarter block (position packets), stands on each for a while,
 * steps off between them, and walks back. The blocks (the metadata of the plates), the player's state, the packets and every entity's state are
 * compared. 260 ticks.
 */
final class ScenarioPlateplayer extends EdgeBase {
    double sx, sy, sz;

    void to(Ctx c, double x) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(x, sy, sy + 1.62, sz, c.p.yaw, c.p.pitch, true));
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            sx = c.p.x;
            sy = c.p.y;
            sz = c.p.z;
            put(c, px + 2, py, pz, 70, 0);
            put(c, px + 4, py, pz, 72, 0);
            put(c, px + 6, py, pz, 132, 0);
        }
        // east in quarter blocks: onto the stone plate (2.5), off it (3.5), onto the wooden plate (4.5), onto the string (6.5)
        double[][] legs = {{10, 2.5}, {60, 3.5}, {90, 4.5}, {130, 5.5}, {140, 6.5}, {180, 0.5}};
        double from = 0.0;
        int t0 = 10;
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
