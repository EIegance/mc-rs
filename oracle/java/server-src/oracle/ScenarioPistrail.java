package oracle;

/**
 * Variant "pistrail" (P14, edge-case soak of pistons next to rails): five lanes (z = pz+1, +3, .. +9), one rail type each (rail,
 * powered, detector, rail, activator... {@link #RAIL}), three set-ups per lane along x, every one switched by redstone blocks
 * that appear and disappear at lane-specific periods and lengths (1-tick pulses included):
 * <ul>
 * <li>A (x = px-7): a sticky piston facing east, a stone block, then three rails with a minecart on the middle one (a chest cart
 * on the second lane...): the piston pushes the stone into the first rail (it breaks and drops), the pull brings the stone back;
 * the powered, detector and activator rails sit on a redstone block under the middle rail from tick 6 on.</li>
 * <li>B (x = px-2): a piston (sticky on odd lanes) facing east pushing two stone blocks that carry rails on top (the rails lose
 * their support), the redstone block above the piston touches the first rail.</li>
 * <li>C (x = px+3): a sticky piston facing up under a stone block with a rail on top (+ a rail to its east, one level down),
 * a normal piston facing up with a rail put on its base, the powering blocks in the floor beside them.</li>
 * </ul>
 * Quasi-connectivity: the first lane's piston A also gets a redstone block two cells above it, which only a block update
 * brings into effect (a stone block put and removed beside it at 90 and 91). Every tick the blocks of the box are compared
 * ({@link EdgeBase}: {@code cdelta}). 240 ticks.
 */
final class ScenarioPistrail extends EdgeBase {
    static final int[] RAIL = {66, 27, 28, 157, 66};
    static final int[] PERIOD = {13, 8, 11, 6, 17};
    static final int[] HOLD = {7, 4, 1, 3, 2};

    void pulse(int lane, int x, int y, int z, int rest, int start, int period, int hold, int end) {
        for (int t = start; t < end; t += period) {
            later(t, x, y, z, 152, 0);
            later(t + hold, x, y, z, rest, 0);
        }
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            int xa = px - 7, xb = px - 2, xc = px + 3;
            for (int k = 0; k < 5; k++) {
                int z = pz + 1 + 2 * k;
                int r = RAIL[k];
                // A
                put(c, xa, py, z, 29, 5);
                put(c, xa + 1, py, z, 1, 0);
                for (int x = xa + 2; x <= xa + 4; x++) put(c, x, py, z, r, 1);
                // B
                put(c, xb, py, z, k % 2 == 0 ? 33 : 29, 5);
                put(c, xb + 1, py, z, 1, 0);
                put(c, xb + 2, py, z, 1, 0);
                put(c, xb + 1, py + 1, z, r, 1);
                put(c, xb + 2, py + 1, z, r, 1);
                // C
                put(c, xc, py - 1, z, 29, 1);
                put(c, xc, py, z, 1, 0);
                put(c, xc, py + 1, z, r, 0);
                put(c, xc + 1, py, z, r, 1);
                put(c, xc + 2, py - 1, z, 33, 1);
                put(c, xc + 2, py, z, r, 1);
                // the schedule
                pulse(k, xa, py + 1, z, 0, 10 + 3 * k, PERIOD[k], HOLD[k], 220);
                pulse(k, xb, py + 1, z, 0, 12 + 3 * k, PERIOD[k] + 1, HOLD[k] + (k % 2), 220);
                pulse(k, xc - 1, py - 1, z, 1, 14 + 3 * k, PERIOD[k] + 3, HOLD[k] + 1, 220);
                pulse(k, xc + 3, py - 1, z, 1, 16 + 3 * k, PERIOD[k] + 5, HOLD[k], 220);
                if (k != 0 && k != 4) {
                    // the powered / detector / activator rails of the lane A line get power from below, off at 120 and on again at 150
                    later(6, xa + 3, py - 1, z, 152, 0);
                    later(120, xa + 3, py - 1, z, 1, 0);
                    later(150, xa + 3, py - 1, z, 152, 0);
                }
            }
            // quasi-connectivity: a redstone block two cells above the first lane's piston A
            later(30, xa, py + 2, pz + 1, 152, 0);
            later(60, xa, py + 2, pz + 1, 0, 0);
            later(90, xa + 1, py + 1, pz + 1, 1, 0);
            later(91, xa + 1, py + 1, pz + 1, 0, 0);
            later(100, xa, py + 3, pz + 3, 152, 0);
            later(104, xa + 1, py + 1, pz + 3, 1, 0);
            later(105, xa + 1, py + 1, pz + 3, 0, 0);
        }
        if (i == 4) {
            for (int k = 0; k < 5; k++) cart(c, k == 1 ? 1 : 0, px - 7 + 3 + 0.5, py, pz + 1 + 2 * k + 0.5);
        }
        runSched(c);
    }
}
