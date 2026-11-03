package oracle;

/**
 * Variant "boatride" (P16, a boat put on every kind of surface, entered, driven a little, left and punched to pieces): one trial
 * of 40 ticks per row of {@link #TRIALS} (a surface block - or a pool for water - one cell east of the player's reach start, with a
 * ceiling over it in some trials). In each: the area is cleared and built (block edits, flags 3), a boat put on the surface (as
 * the boat item does: x + 0.5, top of the surface), the player (survival) right-clicks it (rides it; the client answers the
 * server's teleport next tick), pushes forward for a few ticks, sneaks (leaves it; the answer again), and hits the boat until
 * it breaks. The blocks of the box and every entity's state are compared every tick ({@link EdgeBase}).
 */
final class ScenarioBoatride extends EdgeBase {
    /** {block id, meta, ceiling height (0 none), forward ticks}. A surface 9 is a pool, 111 a pool with a lily pad. */
    static final int[][] TRIALS = {
        {1, 0, 0, 4}, {1, 0, 2, 4}, {1, 0, 3, 4}, {2, 0, 0, 4}, {12, 0, 0, 4}, {79, 0, 0, 8}, {78, 0, 0, 4}, {78, 3, 0, 4},
        {88, 0, 0, 4}, {44, 0, 0, 4}, {44, 8, 3, 4}, {53, 0, 0, 4}, {53, 4, 0, 4}, {20, 0, 2, 4}, {9, 0, 0, 8}, {9, 0, 2, 6},
        {60, 7, 0, 4}, {171, 0, 0, 4}, {85, 0, 0, 4}, {96, 0, 0, 4}, {30, 0, 0, 4}, {33, 1, 0, 4}, {81, 0, 0, 4}, {111, 0, 0, 6},
        {26, 0, 0, 4}, {118, 0, 0, 4}, {54, 2, 0, 4},
    };
    static final int LEN = 40;

    boolean answer;
    int fx, fy, fz, boatNid = -1;

    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        // ChunkIo.waitUntilFinished() opens the probe's IO gate (PlayerProbe.drainIo) and leaves it open ("open:w<n>"): the File IO
        // Thread then writes the tick-900 autosave's chunks while the server thread runs, so the identity-hash order of the ticking
        // set (tickorder) depended on the machine's load (the Oracle and Azure goldens differed at tick 900, 2026-11-02). The gate is
        // closed again before the tick, as ScenarioDims.before does.
        String gate = System.getProperty("oracle.iogate");
        beforeInner(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
    }

    void beforeInner(Ctx c) throws Exception {
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        if (c.i == 1) box(c);
        if (c.i >= 2) cdelta(c);
        if (answer) {
            answerTeleport(c);
            answer = false;
        } else {
            standStill(c);
        }
        int i = c.i;
        if (i == 2) stage(c);
        if (i >= 10) {
            int k = (i - 10) / LEN, t = (i - 10) % LEN;
            if (k < TRIALS.length) trial(c, TRIALS[k], t);
        }
        runSched(c);
    }

    void trial(Ctx c, int[] tr, int t) throws Exception {
        if (t == 0) {
            fx = net.minecraft.util.math.MathHelper.floor(c.p.x);
            fy = net.minecraft.util.math.MathHelper.floor(c.p.y);
            fz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            boatNid = -1;
            for (int x = fx + 1; x <= fx + 4; x++) for (int y = fy; y <= fy + 4; y++) for (int z = fz - 1; z <= fz + 1; z++) cartPut(c, x, y, z, 0, 0, 3);
            int id = tr[0];
            if (id == 9 || id == 111) {
                for (int x = fx + 1; x <= fx + 3; x++) for (int z = fz - 1; z <= fz + 1; z++) cartPut(c, x, fy, z, 9, 0, 3);
                if (id == 111) cartPut(c, fx + 2, fy + 1, fz, 111, 0, 3);
            } else {
                cartPut(c, fx + 2, fy, fz, id, tr[1], 3);
            }
            if (tr[2] > 0) {
                for (int x = fx + 1; x <= fx + 3; x++) for (int z = fz - 1; z <= fz + 1; z++) cartPut(c, x, fy + tr[2], z, 1, 0, 3);
            }
        }
        if (t == 2) boat(c, fx + 2.5, fy + (tr[0] == 111 ? 2.0 : 1.0), fz + 0.5);
        if (t == 4) {
            boatNid = lastBoatId(c);
            if (boatNid >= 0) {
                interact(c, boatNid, 0);
                answer = true;
            }
        }
        if (t >= 6 && t < 6 + tr[3]) input(c, 0.0F, 1.0F, false, false);
        if (t == 16) input(c, 0.0F, 0.0F, false, true);
        if (t == 17) answer = true;
        if (t == 18) input(c, 0.0F, 0.0F, false, false);
        if (t >= 22 && t <= 32 && (t - 22) % 2 == 0 && boatNid >= 0) interact(c, boatNid, 1);
    }
}
