package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "netherwater" (W1): the RAW fluid block items (what /give 8, 9, 10, 11 hands out) placed in the NETHER, in the pit of
 * {@link ScenarioNetheract}. {@code BlockItem.useOn} has no dimension check (only {@code BucketItem} evaporates water there), so
 * the water must appear and flow with the ordinary rules; each test is watched for 100 ticks (the lava spreads fast in the Nether):
 * <ol start="0">
 * <li>stationary water (9) and flowing water (8) placed on the floor;</li>
 * <li>stationary lava (11) and flowing lava (10) placed on the floor;</li>
 * <li>water (9) between two lava sources (11): obsidian, and flowing lava (10) running into the water: cobblestone;</li>
 * <li>water (9) placed INTO a lava source, lava (11) placed INTO a water source (both replace the fluid), flowing ones onto sources;</li>
 * <li>water (9) and lava (10) placed against the side of a netherrack column and at its top, mid-air, falling.</li>
 * </ol>
 * Records as {@link ScenarioNetheract}; the Nether's blocks around the pit are dumped at the end of each test ({@code ndump}).
 */
final class ScenarioNetherwater extends ScenarioNether {
    ScenarioNetherwater() {
        walkTicks = 40;
        dumpRadius = 1;
    }

    int fx, fy, fz;
    /** The first tick (since the arrival) of each test. */
    static final int[] START = {66, 166, 266, 366, 466};
    static final int TESTS = 5;

    void netherPrep(Ctx c, int nx, int nz) {
        int r = 36;
        nfill(c, nx - r - 4, 0, nz - r - 4, nx + r + 4, 25, nz + r + 4, 87);
        nfill(c, nx - r - 4, 26, nz - r - 4, nx + r + 4, 104, nz + r + 4, 20);
        nfill(c, nx - r, 40, nz - r, nx + r, 100, nz + r, 0);
    }

    /** The client turning to look at a point (the pitch and yaw the next packets carry). */
    void aim(Ctx c, double x, double y, double z) {
        double dx = x - c.p.x, dz = z - c.p.z;
        double dy = y - (c.p.y + 1.62);
        lookYaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        lookPitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
    }

    void useBlock(Ctx c, int x, int y, int z, int face, int item, int count, int dmg) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, item, count, dmg, 0.5F, 1.0F, 0.5F));
    }

    /** The raw block item {@code item} handed to slot 0 and used on face {@code face} of the block (x, y, z). */
    void place(Ctx c, int item, int x, int y, int z, int face) throws Exception {
        nheld(c, 0, item, 2, 0);
        useBlock(c, x, y, z, face, item, 2, 0);
    }

    /** The room around the pit emptied and its floor rebuilt, so each test starts on a clean floor. */
    void pit(Ctx c) {
        nfill(c, fx - 12, fy - 3, fz - 12, fx + 12, fy - 1, fz + 12, 87);
        nfill(c, fx - 12, fy, fz - 12, fx + 12, fy + 6, fz + 12, 0);
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 60) {
            fx = MathHelper.floor(c.p.x + offX(4.0, 0.0));
            fz = MathHelper.floor(c.p.z + offZ(4.0, 0.0));
            fy = MathHelper.floor(c.p.y);
        }
        int k = -1;
        for (int j = 0; j < TESTS; j++) if (since >= START[j]) k = j;
        if (k < 0) return;
        int ph = since - START[k];
        if (ph == 95) dumpAround(c, c.i - 1);
        if (ph >= 20) return;
        double cxd = fx + 0.5, czd = fz + 0.5;
        if (ph == 0) pit(c);
        if (ph == 1) aim(c, cxd, fy, czd);
        switch (k) {
            case 0: // stationary water, flowing water (two sources one block apart: the block between becomes a source)
                if (ph == 2) place(c, 9, fx - 1, fy - 1, fz, 1);
                if (ph == 6) place(c, 8, fx + 1, fy - 1, fz, 1);
                break;
            case 1: // stationary lava, flowing lava
                if (ph == 2) place(c, 11, fx - 2, fy - 1, fz, 1);
                if (ph == 6) place(c, 10, fx + 2, fy - 1, fz, 1);
                break;
            case 2: // water between lava sources, flowing lava running into water
                if (ph == 2) place(c, 11, fx - 2, fy - 1, fz, 1);
                if (ph == 4) place(c, 11, fx + 2, fy - 1, fz, 1);
                if (ph == 8) place(c, 9, fx, fy - 1, fz, 1);
                if (ph == 12) place(c, 10, fx, fy - 1, fz + 2, 1);
                break;
            case 3: // fluid placed into the other fluid's source blocks
                if (ph == 0) {
                    nsetb(c, fx - 2, fy, fz, 11, 0, 3);
                    nsetb(c, fx + 2, fy, fz, 9, 0, 3);
                }
                if (ph == 2) place(c, 9, fx - 2, fy - 1, fz, 1);
                if (ph == 6) place(c, 11, fx + 2, fy - 1, fz, 1);
                if (ph == 10) place(c, 8, fx - 2, fy - 1, fz, 1);
                if (ph == 14) place(c, 10, fx + 2, fy - 1, fz, 1);
                break;
            case 4: // against a column of netherrack, and on top of it
                if (ph == 0) nfill(c, fx, fy, fz, fx, fy + 2, fz, 87);
                if (ph == 2) place(c, 9, fx, fy + 1, fz, 4);
                if (ph == 6) place(c, 10, fx, fy + 1, fz, 5);
                if (ph == 10) place(c, 9, fx, fy + 2, fz, 1);
                if (ph == 14) place(c, 11, fx, fy + 1, fz, 3);
                break;
        }
    }
}
