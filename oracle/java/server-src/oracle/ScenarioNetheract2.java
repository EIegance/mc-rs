package oracle;

import net.minecraft.inventory.Inventory;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "netheract2" (S3): items and mobs in the NETHER, in the pit of {@link ScenarioNetheract}:
 * <ol start="0">
 * <li>a boat placed on a lava source;</li>
 * <li>snowballs and eggs thrown at the floor;</li>
 * <li>splash potions (swiftness, healing, water);</li>
 * <li>a dispenser (the Random pinned) holding a water bucket and a lava bucket, fired by a redstone block twice (the water
 *     evaporates: {@code BucketItem.place});</li>
 * <li>a fishing rod cast towards lava and reeled in;</li>
 * <li>eyes of ender (the Nether has no stronghold), an empty map used (its data belongs to the Nether), the filled map;</li>
 * <li>a cake placed and eaten, a cauldron placed and filled with water (the cauldron is no bucket: it holds water in the
 *     Nether), a bottle filled from it;</li>
 * <li>two cows and two pigs from spawn eggs, fed wheat and carrots (love, a baby);</li>
 * <li>ender pearls thrown;</li>
 * <li>TNT lit with flint and steel (the blast in the room).</li>
 * </ol>
 * Records as {@link ScenarioNetheract} plus {@code cset} / {@code dpin} (a container's stack and a dispenser's Random in the Nether).
 */
final class ScenarioNetheract2 extends ScenarioNether {
    ScenarioNetheract2() {
        walkTicks = 40;
        dumpRadius = 1;
    }

    int fx, fy, fz;
    static final int[] START = {66, 78, 90, 102, 122, 134, 146, 158, 224, 238};
    static final int TESTS = 10;

    void netherPrep(Ctx c, int nx, int nz) {
        int r = 36;
        nfill(c, nx - r - 4, 0, nz - r - 4, nx + r + 4, 25, nz + r + 4, 87);
        nfill(c, nx - r - 4, 26, nz - r - 4, nx + r + 4, 104, nz + r + 4, 20);
        nfill(c, nx - r, 40, nz - r, nx + r, 100, nz + r, 0);
    }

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

    void pit(Ctx c) {
        nfill(c, fx - 2, fy - 3, fz - 2, fx + 2, fy - 1, fz + 2, 87);
        nfill(c, fx - 2, fy, fz - 2, fx + 2, fy + 4, fz + 2, 0);
    }

    /** A stack in a slot of the container at (x, y, z) in the Nether, recorded as {@code cset}. */
    void cont(Ctx c, int x, int y, int z, int slot, int id, int count, int damage) {
        ((Inventory) c.server.worlds[1].getBlockEntity(x, y, z)).setItem(slot, new ItemStack(id, count, damage));
        c.lines.add("cset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:0");
    }

    void pin(Ctx c, int x, int y, int z, long seed) throws Exception {
        java.lang.reflect.Field rf = Names.field(net.minecraft.block.entity.DispenserBlockEntity.class, "random");
        rf.setAccessible(true);
        rf.set(c.server.worlds[1].getBlockEntity(x, y, z), new java.util.Random(seed));
        c.lines.add("dpin i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " l:" + seed);
    }

    /** The first {@code n}-th cow / pig of the Nether (by its place in the entity list). */
    int animal(Ctx c, Class<?> kind, int n) {
        int seen = 0;
        for (Object o : c.server.worlds[1].entities) {
            if (kind.isInstance(o) && ++seen > n) return ((net.minecraft.entity.Entity) o).networkId;
        }
        return -1;
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 60) {
            fx = MathHelper.floor(c.p.x + offX(4.0, 0.0));
            fz = MathHelper.floor(c.p.z + offZ(4.0, 0.0));
            fy = MathHelper.floor(c.p.y);
        }
        if (since == START[TESTS - 1] + 90) dumpAround(c, c.i - 1);
        int k = -1;
        for (int j = 0; j < TESTS; j++) if (since >= START[j]) k = j;
        if (k < 0) return;
        int ph = since - START[k];
        double cxd = fx + 0.5, czd = fz + 0.5;
        switch (k) {
            case 0: // a boat on lava
                if (ph == 0) {
                    pit(c);
                    nsetb(c, fx, fy, fz, 11, 0, 3);
                }
                if (ph == 1) nheld(c, 0, 333, 2, 0);
                if (ph == 2) aim(c, cxd, fy + 0.5, czd);
                if (ph == 3) useAir(c, 333, 2, 0);
                if (ph == 8) dumpAround(c, c.i - 1);
                break;
            case 1: // snowballs and eggs
                if (ph == 0) pit(c);
                if (ph == 1) aim(c, cxd, fy, czd + 2.0);
                if (ph == 2) {
                    nheld(c, 0, 332, 16, 0);
                    useAir(c, 332, 16, 0);
                }
                if (ph == 4) useAir(c, 332, 15, 0);
                if (ph == 6) {
                    nheld(c, 0, 344, 16, 0);
                    useAir(c, 344, 16, 0);
                }
                if (ph == 8) useAir(c, 344, 15, 0);
                if (ph == 10) useAir(c, 344, 14, 0);
                break;
            case 2: // splash potions
                if (ph == 0) pit(c);
                if (ph == 1) aim(c, cxd, fy, czd + 1.0);
                if (ph == 2) {
                    nheld(c, 0, 373, 1, 16386);
                    useAir(c, 373, 1, 16386);
                }
                if (ph == 5) {
                    nheld(c, 0, 373, 1, 16389);
                    useAir(c, 373, 1, 16389);
                }
                if (ph == 8) {
                    nheld(c, 0, 373, 1, 16384);
                    useAir(c, 373, 1, 16384);
                }
                break;
            case 3: // a dispenser with a water bucket and a lava bucket
                if (ph == 0) {
                    pit(c);
                    nsetb(c, fx, fy, fz, 23, 5, 2);
                }
                if (ph == 1) {
                    cont(c, fx, fy, fz, 0, 326, 1, 0);
                    cont(c, fx, fy, fz, 1, 327, 1, 0);
                    pin(c, fx, fy, fz, 5150);
                }
                if (ph == 2) nsetb(c, fx, fy + 1, fz, 152, 0, 3);
                if (ph == 6) nsetb(c, fx, fy + 1, fz, 0, 0, 3);
                if (ph == 8) nsetb(c, fx, fy + 1, fz, 152, 0, 3);
                break;
            case 4: // a fishing rod towards lava
                if (ph == 0) {
                    pit(c);
                    nsetb(c, fx, fy, fz + 2, 11, 0, 3);
                }
                if (ph == 1) {
                    nheld(c, 0, 346, 1, 0);
                    aim(c, cxd, fy + 0.5, fz + 2.5);
                }
                if (ph == 2) useAir(c, 346, 1, 0);
                if (ph == 12) useAir(c, 346, 1, 0);
                break;
            case 5: // eyes of ender and maps
                if (ph == 2) {
                    nheld(c, 0, 381, 2, 0);
                    useAir(c, 381, 2, 0);
                }
                if (ph == 4) useAir(c, 381, 1, 0);
                if (ph == 6) {
                    nheld(c, 0, 395, 1, 0);
                    useAir(c, 395, 1, 0);
                }
                if (ph == 9) useAir(c, 358, 1, 0);
                break;
            case 6: // cake and cauldron
                if (ph == 0) pit(c);
                if (ph == 2) {
                    nheld(c, 0, 354, 1, 0);
                    useBlock(c, fx, fy - 1, fz, 1, 354, 1, 0);
                }
                if (ph == 4) useBlock(c, fx, fy, fz, 1, -1, 0, 0);
                if (ph == 5) {
                    nheld(c, 0, 380, 1, 0);
                    useBlock(c, fx + 1, fy - 1, fz, 1, 380, 1, 0);
                }
                if (ph == 7) {
                    nheld(c, 0, 326, 1, 0);
                    useBlock(c, fx + 1, fy, fz, 1, 326, 1, 0);
                }
                if (ph == 9) {
                    nheld(c, 0, 374, 2, 0);
                    useBlock(c, fx + 1, fy, fz, 1, 374, 2, 0);
                }
                break;
            case 7: // cows and pigs from spawn eggs, fed
                if (ph == 0) pit(c);
                if (ph == 2) {
                    nheld(c, 0, 383, 4, 92);
                    useBlock(c, fx - 1, fy - 1, fz, 1, 383, 4, 92);
                }
                if (ph == 3) useBlock(c, fx + 1, fy - 1, fz, 1, 383, 3, 92);
                if (ph == 4) {
                    nheld(c, 0, 383, 2, 90);
                    useBlock(c, fx, fy - 1, fz + 1, 1, 383, 2, 90);
                }
                if (ph == 5) useBlock(c, fx, fy - 1, fz - 1, 1, 383, 1, 90);
                if (ph == 7) nheld(c, 0, 296, 2, 0);
                if (ph == 8) interact(c, animal(c, net.minecraft.entity.living.mob.passive.animal.CowEntity.class, 0), 0);
                if (ph == 9) interact(c, animal(c, net.minecraft.entity.living.mob.passive.animal.CowEntity.class, 1), 0);
                if (ph == 10) nheld(c, 0, 391, 2, 0);
                if (ph == 11) interact(c, animal(c, net.minecraft.entity.living.mob.passive.animal.PigEntity.class, 0), 0);
                if (ph == 12) interact(c, animal(c, net.minecraft.entity.living.mob.passive.animal.PigEntity.class, 1), 0);
                break;
            case 8: // ender pearls
                if (ph == 1) aim(c, cxd, fy, czd + 4.0);
                if (ph == 2) {
                    nheld(c, 0, 368, 4, 0);
                    useAir(c, 368, 4, 0);
                }
                if (ph == 8) useAir(c, 368, 3, 0);
                break;
            case 9: // TNT lit
                if (ph == 0) {
                    pit(c);
                    nsetb(c, fx + 1, fy, fz, 46, 0, 2);
                }
                if (ph == 2) {
                    nheld(c, 0, 259, 1, 0);
                    useBlock(c, fx + 1, fy, fz, 1, 259, 1, 0);
                }
                break;
        }
    }
}
