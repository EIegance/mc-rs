package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "netheract" (S3): the player's tools and blocks in the NETHER (the dimension x action matrix), after the portal journey
 * of {@link ScenarioNether} in the glass-shelled room of {@link ScenarioNetherbed}. A 5 x 5 pit of netherrack (rebuilt before
 * each test with {@code nfill}) lies four blocks ahead of the client; each test is a few packets of the client at fixed ticks:
 * <ol start="0">
 * <li>a water bucket emptied on the floor ({@code BucketItem.place}: the Nether's water evaporates: a fizz, 8 smoke particles, no
 *     water);</li>
 * <li>a lava bucket on the floor (it spreads fast, {@code FlowingLiquidBlock}); a water bucket on the lava source; an empty bucket
 *     takes the source;</li>
 * <li>flint and steel and a fire charge on netherrack;</li>
 * <li>ice placed, mined with a diamond pickaxe, mined with silk touch (no water in the Nether: {@code IceBlock.afterMinedByPlayer});</li>
 * <li>a sapling and bone meal on netherrack; a sapling on dirt and bone meal on it;</li>
 * <li>a field of ice over glowstone (random ticks melt it: {@code IceBlock.tick}, the Nether removes it without water).</li>
 * </ol>
 * Records are those of {@link ScenarioNether} ({@code nfill}, {@code nsetb}, {@code nheld} with an optional enchantment: {@code
 * nheld i:tick i:slot i:id i:count i:damage [i:ench i:level]}, the client's packets). The Nether's blocks around the pit are
 * dumped at the end ({@code ndump}).
 */
final class ScenarioNetheract extends ScenarioNether {
    ScenarioNetheract() {
        walkTicks = 40;
        dumpRadius = 1;
    }

    int fx, fy, fz;
    /** The first tick (since the arrival) of each test. */
    static final int[] START = {66, 78, 90, 102, 114, 126, 138, 150, 162, 174, 186};
    static final int TESTS = 11;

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

    void useAir(Ctx c, int item, int count, int dmg) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, item, count, dmg, 0.0F, 0.0F, 0.0F));
    }

    void useBlock(Ctx c, int x, int y, int z, int face, int item, int count, int dmg) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, item, count, dmg, 0.5F, 1.0F, 0.5F));
    }

    void hand(Ctx c, int action, int x, int y, int z) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(action, x, y, z, 1));
    }

    /** A stack with an enchantment in a hotbar slot, recorded as {@code nheld ... i:ench i:level}. */
    void nheldEnch(Ctx c, int slot, int id, int count, int damage, int ench, int level) {
        ItemStack s = new ItemStack(id, count, damage);
        s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench], level);
        c.p.inventory.items[slot] = s;
        c.lines.add("nheld i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:" + ench + " i:" + level);
    }

    void pit(Ctx c) {
        nfill(c, fx - 2, fy - 3, fz - 2, fx + 2, fy - 1, fz + 2, 87);
        nfill(c, fx - 2, fy, fz - 2, fx + 2, fy + 4, fz + 2, 0);
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 60) {
            fx = MathHelper.floor(c.p.x + offX(4.0, 0.0));
            fz = MathHelper.floor(c.p.z + offZ(4.0, 0.0));
            fy = MathHelper.floor(c.p.y);
        }
        if (since == 56) {
            // the field of ice over glowstone, away from the pit: 15 x 15 (random ticks melt it)
            int ix = MathHelper.floor(c.p.x + offX(0.0, 10.0));
            int iz = MathHelper.floor(c.p.z + offZ(0.0, 10.0));
            int iy = MathHelper.floor(c.p.y);
            nfill(c, ix - 7, iy + 3, iz - 7, ix + 7, iy + 3, iz + 7, 89);
            nfill(c, ix - 7, iy + 4, iz - 7, ix + 7, iy + 4, iz + 7, 79);
        }
        if (since == START[TESTS - 1] + 40) dumpAround(c, c.i - 1);
        int k = -1;
        for (int j = 0; j < TESTS; j++) if (since >= START[j]) k = j;
        if (k < 0) return;
        int ph = since - START[k];
        if (ph >= 12) return;
        if (ph == 11 && (k == 1 || k == 3 || k == 4 || k == 6 || k == 7 || k == 9)) dumpAround(c, c.i - 1);
        double cxd = fx + 0.5, czd = fz + 0.5;
        switch (k) {
            case 0: // water on the floor
                if (ph == 0) pit(c);
                if (ph == 1) aim(c, cxd, fy, czd);
                if (ph == 2) {
                    nheld(c, 0, 326, 1, 0);
                    useAir(c, 326, 1, 0);
                }
                break;
            case 1: // lava on the floor
                if (ph == 0) pit(c);
                if (ph == 1) aim(c, cxd, fy, czd);
                if (ph == 2) {
                    nheld(c, 0, 327, 1, 0);
                    useAir(c, 327, 1, 0);
                }
                break;
            case 2: // water on the lava source
                if (ph == 1) aim(c, cxd, fy, czd);
                if (ph == 2) {
                    nheld(c, 0, 326, 1, 0);
                    useAir(c, 326, 1, 0);
                }
                break;
            case 3: // an empty bucket takes the lava source
                if (ph == 1) aim(c, cxd, fy + 0.5, czd);
                if (ph == 2) {
                    nheld(c, 0, 325, 1, 0);
                    useAir(c, 325, 1, 0);
                }
                break;
            case 4: // flint and steel on netherrack, a fire charge beside it
                if (ph == 0) pit(c);
                if (ph == 1) aim(c, cxd, fy, czd);
                if (ph == 2) {
                    nheld(c, 0, 259, 1, 0);
                    useBlock(c, fx, fy - 1, fz, 1, 259, 1, 0);
                }
                if (ph == 4) {
                    nheld(c, 0, 385, 2, 0);
                    useBlock(c, fx + 1, fy - 1, fz, 1, 385, 2, 0);
                }
                if (ph == 6) useBlock(c, fx - 1, fy - 1, fz, 1, 385, 1, 0);
                break;
            case 5: // ice placed
                if (ph == 0) pit(c);
                if (ph == 2) {
                    nheld(c, 0, 79, 3, 0);
                    useBlock(c, fx, fy - 1, fz, 1, 79, 3, 0);
                }
                if (ph == 4) useBlock(c, fx + 1, fy - 1, fz, 1, 79, 2, 0);
                break;
            case 6: // ice mined with a diamond pickaxe
                if (ph == 0) {
                    pit(c);
                    nsetb(c, fx, fy, fz, 79, 0, 3);
                }
                if (ph == 1) nheld(c, 0, 278, 1, 0);
                if (ph == 2) hand(c, 0, fx, fy, fz);
                if (ph == 5) hand(c, 2, fx, fy, fz);
                break;
            case 7: // ice mined with silk touch
                if (ph == 0) {
                    pit(c);
                    nsetb(c, fx, fy, fz, 79, 0, 3);
                }
                if (ph == 1) nheldEnch(c, 0, 278, 1, 0, 33, 1);
                if (ph == 2) hand(c, 0, fx, fy, fz);
                if (ph == 5) hand(c, 2, fx, fy, fz);
                break;
            case 8: // a sapling and bone meal on netherrack
                if (ph == 0) pit(c);
                if (ph == 2) {
                    nheld(c, 0, 6, 2, 0);
                    useBlock(c, fx, fy - 1, fz, 1, 6, 2, 0);
                }
                if (ph == 4) {
                    nheld(c, 0, 351, 3, 15);
                    useBlock(c, fx, fy - 1, fz, 1, 351, 3, 15);
                }
                break;
            case 9: // a sapling on dirt, bone meal on it
                if (ph == 0) {
                    pit(c);
                    nsetb(c, fx, fy - 1, fz, 3, 0, 2);
                    nsetb(c, fx, fy, fz, 6, 0, 2);
                }
                if (ph == 1) nheld(c, 0, 351, 6, 15);
                if (ph == 2 || ph == 4 || ph == 6 || ph == 8) useBlock(c, fx, fy, fz, 1, 351, 6, 15);
                break;
            case 10: // redstone dust and torches placed on netherrack; a daylight sensor (no sky: it keeps its metadata)
                if (ph == 0) {
                    pit(c);
                    nsetb(c, fx - 2, fy, fz - 2, 151, 7, 2);
                }
                if (ph == 2) {
                    nheld(c, 0, 331, 4, 0);
                    useBlock(c, fx, fy - 1, fz, 1, 331, 4, 0);
                }
                if (ph == 4) {
                    nheld(c, 0, 50, 4, 0);
                    useBlock(c, fx + 1, fy - 1, fz, 1, 50, 4, 0);
                }
                if (ph == 6) {
                    nheld(c, 0, 76, 4, 0);
                    useBlock(c, fx - 1, fy - 1, fz, 1, 76, 4, 0);
                }
                break;
        }
    }
}
