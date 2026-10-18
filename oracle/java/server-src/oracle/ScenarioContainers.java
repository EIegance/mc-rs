package oracle;

import net.minecraft.inventory.Inventory;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "containers" (S3): every container block x hoppers, droppers, comparators and the player. Nine lanes along x (each lane's
 * hoppers move items on their own from tick 3; the droppers fire on redstone block pulses from 6; the comparators sit east of
 * their container with a redstone lamp behind them):
 * <ol start="0">
 * <li>a brewing stand with a hopper above it (chest above that: cobblestone, nether wart, blaze powder, glass bottles: the
 *     ingredient slot only takes ingredients) and three water bottles in its potion slots;</li>
 * <li>an empty brewing stand with a hopper beside it (facing it) fed from a chest: glass bottles, water, a speed potion, nether
 *     wart (potion slots only: the bottles stack up in slot 0);</li>
 * <li>a brewing stand above a hopper above a chest (the hopper pulls the potion slots, never the ingredient);</li>
 * <li>two jukeboxes: the player puts the 12 discs into the first one after the other and takes each out again (a comparator
 *     reads {@code id + 1 - 2256}); a dispenser, a dropper and a hopper face the others (jukeboxes are no inventories);</li>
 * <li>a beacon between two hoppers (chest, hopper, beacon, hopper, chest): only emeralds, diamonds and gold / iron ingots go in
 *     and the lower hopper takes them out again;</li>
 * <li>a trapped chest fed by a hopper from a chest above it, a chest above a hopper that fills a trapped chest below, both read by
 *     comparators;</li>
 * <li>a furnace with hoppers above (inputs), beside (fuel) and below (output), a comparator;</li>
 * <li>a brewing stand with a dropper beside it and a dropper above it (potion slots from the side, the ingredient slot from the
 *     top, pulses of a redstone block);</li>
 * <li>a row of droppers facing, one after the other: chest, trapped chest, furnace, dispenser, dropper, hopper, beacon, enchanting
 *     table, ender chest, jukebox.</li>
 * </ol>
 * From 140 the containers are broken one per tick (their contents scatter; a beacon's and a jukebox-less one's do not). Every
 * container is saved with its chunks ({@code cartchunk}). Records are those of {@link CartBase} / {@link StageMode}.
 */
final class ScenarioContainers extends CartBase {
    static final int LANE = 6;
    int[] bx = new int[10];
    int zr;
    final java.util.List<int[]> breaks = new java.util.ArrayList<int[]>();
    int jx, jz;

    /** A stack in a slot of the container at (x, y, z), recorded as {@code cset i:tick x y z slot id count damage 0}. */
    void cont(Ctx c, int x, int y, int z, int slot, int id, int count, int damage) {
        ((Inventory) c.world.getBlockEntity(x, y, z)).setItem(slot, new ItemStack(id, count, damage));
        c.lines.add("cset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:0");
    }

    void pin(Ctx c, int x, int y, int z, long seed) throws Exception {
        java.lang.reflect.Field rf = Names.field(net.minecraft.block.entity.DispenserBlockEntity.class, "random");
        rf.setAccessible(true);
        rf.set(c.world.getBlockEntity(x, y, z), new java.util.Random(seed));
        c.lines.add("dpin i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " l:" + seed);
    }

    /** A comparator east of (x, y, z) reading it, and a lamp behind the comparator. */
    void comp(Ctx c, int x, int y, int z) {
        putLate(c, x + 1, y, z, 149, 1, 3);
        putLate(c, x + 2, y, z, 123, 0, 3);
    }

    void brk(int x, int y, int z) {
        breaks.add(new int[]{x, y, z});
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            // the brewing stand block's own Random (the other container blocks' are pinned by the probe)
            net.minecraft.block.Block blk = net.minecraft.block.Block.BY_ID[117];
            java.lang.reflect.Field rf = null;
            for (java.lang.reflect.Field f : blk.getClass().getDeclaredFields()) {
                if (f.getType() == java.util.Random.class && !java.lang.reflect.Modifier.isStatic(f.getModifiers())) rf = f;
            }
            rf.setAccessible(true);
            ((java.util.Random) rf.get(blk)).setSeed(6000 + 117);
            PotionUtil.pinItemRandom(c, 3030);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            zr = pz + 3;
            for (int k = 0; k < 10; k++) bx[k] = px - 20 + LANE * k;
            fill(c, px - 22, py, pz - 1, px + 44, py + 6, pz + 22, 0);
            fill(c, px - 22, py - 3, pz - 1, px + 44, py - 1, pz + 22, 1);
            int z = zr;
            // 0: brewing stand under a hopper under a chest
            int x = bx[0] + 2;
            put(c, x, py, z, 117, 0);
            put(c, x, py + 1, z, 154, 0);
            put(c, x, py + 2, z, 54, 2);
            // 1: a hopper beside a brewing stand, a chest above the hopper
            x = bx[1] + 3;
            put(c, x, py, z, 117, 0);
            put(c, x - 1, py, z, 154, 5);
            put(c, x - 1, py + 1, z, 54, 2);
            // 2: chest, hopper, brewing stand (the floor is replaced)
            x = bx[2] + 2;
            put(c, x, py - 1, z, 54, 2);
            put(c, x, py, z, 154, 0);
            put(c, x, py + 1, z, 117, 0);
            put(c, x + 1, py, z, 1, 0);
            // 3: jukeboxes
            jx = bx[3] + 2;
            jz = pz + 3;
            put(c, jx, py, jz, 84, 0);
            put(c, jx, py, jz + 1, 84, 0);
            put(c, jx, py, jz + 2, 154, 2);
            put(c, jx, py + 1, jz + 2, 54, 2);
            put(c, jx - 1, py, jz + 1, 158, 5);
            put(c, jx, py, jz - 1, 23, 3);
            // 4: chest, hopper, beacon, hopper, chest
            x = bx[4] + 2;
            put(c, x, py + 3, z, 54, 2);
            put(c, x, py + 2, z, 154, 0);
            put(c, x, py + 1, z, 138, 0);
            put(c, x, py, z, 154, 0);
            put(c, x, py - 1, z, 54, 2);
            put(c, x + 1, py, z, 1, 0);
            // 5: trapped chests
            x = bx[5] + 2;
            put(c, x, py, z, 146, 2);
            put(c, x, py + 1, z, 154, 0);
            put(c, x, py + 2, z, 54, 2);
            put(c, x, py - 1, z + 4, 146, 2);
            put(c, x, py, z + 4, 154, 0);
            put(c, x, py + 1, z + 4, 54, 2);
            put(c, x + 1, py, z + 4, 1, 0);
            // 6: furnace with three hoppers
            x = bx[6] + 2;
            put(c, x, py, z, 61, 2);
            put(c, x, py + 1, z, 154, 0);
            put(c, x, py + 2, z, 54, 2);
            put(c, x - 1, py, z, 154, 5);
            put(c, x - 1, py + 1, z, 54, 2);
            put(c, x, py - 1, z, 154, 0);
            put(c, x, py - 2, z, 54, 2);
            // 7: droppers around a brewing stand
            x = bx[7] + 3;
            put(c, x, py, z, 117, 0);
            put(c, x - 1, py, z, 158, 5);
            put(c, x, py + 1, z, 158, 0);
            // 8: the row of dropper targets
            int[] targets = {54, 146, 61, 23, 158, 154, 138, 116, 130, 84};
            x = bx[8] + 2;
            for (int k = 0; k < targets.length; k++) {
                int tz = pz + 1 + 2 * k;
                int meta = targets[k] == 158 || targets[k] == 154 ? 0 : targets[k] == 23 ? 3 : targets[k] == 84 || targets[k] == 138 || targets[k] == 116 ? 0 : 2;
                put(c, x, py, tz, targets[k], meta);
                put(c, x - 1, py, tz, 158, 5);
            }
            // 9: chest, hopper, dispenser, hopper, dropper; and hopper into hopper into a chest
            x = bx[9] + 2;
            put(c, x, py + 2, z, 54, 2);
            put(c, x, py + 1, z, 154, 0);
            put(c, x, py, z, 23, 3);
            put(c, x, py - 1, z, 154, 0);
            put(c, x, py - 2, z, 158, 0);
            put(c, x, py + 1, z + 4, 54, 2);
            put(c, x, py, z + 4, 154, 5);
            put(c, x + 1, py, z + 4, 154, 0);
            put(c, x + 1, py - 1, z + 4, 54, 2);
        }
        if (i == 3) {
            int z = zr;
            int x = bx[0] + 2;
            for (int s = 0; s < 3; s++) cont(c, x, py, z, s, 373, 1, 0);
            cont(c, x, py + 2, z, 0, 4, 2, 0);
            cont(c, x, py + 2, z, 1, 372, 3, 0);
            cont(c, x, py + 2, z, 2, 377, 1, 0);
            cont(c, x, py + 2, z, 3, 374, 3, 0);
            x = bx[1] + 3;
            cont(c, x - 1, py + 1, z, 0, 374, 5, 0);
            cont(c, x - 1, py + 1, z, 1, 373, 1, 0);
            cont(c, x - 1, py + 1, z, 2, 372, 2, 0);
            cont(c, x - 1, py + 1, z, 3, 373, 1, 8194);
            cont(c, x - 1, py + 1, z, 4, 374, 2, 0);
            x = bx[2] + 2;
            cont(c, x, py + 1, z, 0, 374, 3, 0);
            cont(c, x, py + 1, z, 1, 373, 1, 16);
            cont(c, x, py + 1, z, 2, 373, 1, 8194);
            cont(c, x, py + 1, z, 3, 353, 4, 0);
            cont(c, jx, py + 1, jz + 2, 0, 2257, 1, 0);
            cont(c, jx - 1, py, jz + 1, 0, 2258, 2, 0);
            pin(c, jx - 1, py, jz + 1, 3101);
            cont(c, jx, py, jz - 1, 0, 2259, 2, 0);
            pin(c, jx, py, jz - 1, 3102);
            x = bx[4] + 2;
            int[][] top = {{265, 3}, {4, 2}, {264, 2}, {388, 1}, {266, 2}, {265, 64}, {263, 1}};
            for (int s = 0; s < top.length; s++) cont(c, x, py + 3, z, s, top[s][0], top[s][1], 0);
            x = bx[5] + 2;
            cont(c, x, py + 2, z, 0, 4, 5, 0);
            cont(c, x, py + 2, z, 1, 280, 3, 0);
            cont(c, x, py + 2, z, 2, 276, 1, 5);
            cont(c, x, py + 1, z + 4, 0, 4, 20, 0);
            cont(c, x, py + 1, z + 4, 1, 12, 7, 0);
            cont(c, x, py + 1, z + 4, 5, 276, 1, 7);
            x = bx[6] + 2;
            cont(c, x, py + 2, z, 0, 15, 4, 0);
            cont(c, x, py + 2, z, 1, 12, 3, 0);
            cont(c, x, py + 2, z, 2, 263, 2, 0);
            cont(c, x - 1, py + 1, z, 0, 263, 4, 0);
            cont(c, x - 1, py + 1, z, 1, 15, 2, 0);
            cont(c, x - 1, py + 1, z, 2, 5, 3, 0);
            cont(c, x - 1, py + 1, z, 3, 325, 1, 0);
            x = bx[7] + 3;
            cont(c, x - 1, py, z, 0, 374, 3, 0);
            cont(c, x - 1, py, z, 1, 373, 1, 0);
            cont(c, x - 1, py, z, 2, 372, 2, 0);
            cont(c, x - 1, py, z, 3, 373, 1, 16);
            pin(c, x - 1, py, z, 3103);
            cont(c, x, py + 1, z, 0, 353, 3, 0);
            cont(c, x, py + 1, z, 1, 348, 2, 0);
            cont(c, x, py + 1, z, 2, 4, 2, 0);
            cont(c, x, py + 1, z, 3, 372, 2, 0);
            pin(c, x, py + 1, z, 3104);
            x = bx[8] + 2;
            x = bx[9] + 2;
            cont(c, x, py + 2, z, 0, 4, 3, 0);
            cont(c, x, py + 2, z, 1, 280, 2, 0);
            cont(c, x, py, z, 0, 263, 2, 0);
            cont(c, x, py, z, 1, 287, 1, 0);
            cont(c, x, py, z, 2, 4, 64, 0);
            cont(c, x, py + 1, z + 4, 0, 280, 4, 0);
            cont(c, x, py + 1, z + 4, 1, 265, 2, 0);
            x = bx[8] + 2;
            for (int k = 0; k < 10; k++) {
                int tz = pz + 1 + 2 * k;
                cont(c, x - 1, py, tz, 0, 263, 3, 0);
                cont(c, x - 1, py, tz, 1, 4, 3, 0);
                pin(c, x - 1, py, tz, 3110 + k);
            }
        }
        if (i == 4) {
            int z = zr;
            comp(c, bx[0] + 2, py, z);
            comp(c, bx[1] + 3, py, z);
            putLate(c, bx[2] + 3, py + 1, zr, 149, 1, 3);
            putLate(c, bx[2] + 4, py + 1, zr, 123, 0, 3);
            comp(c, jx, py, jz);
            comp(c, jx, py, jz + 1);
            putLate(c, bx[4] + 3, py + 1, zr, 149, 1, 3);
            putLate(c, bx[4] + 4, py + 1, zr, 123, 0, 3);
            comp(c, bx[5] + 2, py, z);
            putLate(c, bx[5] + 3, py + 1, z + 4, 149, 1, 3);
            putLate(c, bx[5] + 4, py + 1, z + 4, 123, 0, 3);
            comp(c, bx[6] + 2, py, z);
            comp(c, bx[7] + 3, py, z);
            comp(c, bx[9] + 2, py, z);
            comp(c, bx[9] + 2, py - 2, z);
        }
        // pulses of the redstone blocks over the droppers and the dispenser
        int[] pulses = {6, 14, 22, 30, 38, 46};
        for (int p : pulses) {
            if (i == p) {
                putLate(c, bx[7] + 2, py + 1, zr, 152, 0, 3);
                putLate(c, jx - 1, py + 1, jz + 1, 152, 0, 3);
                putLate(c, jx, py + 1, jz - 1, 152, 0, 3);
                for (int k = 0; k < 10; k++) putLate(c, bx[8] + 1, py + 1, pz + 1 + 2 * k, 152, 0, 3);
            }
            if (i == p + 3) {
                putLate(c, bx[7] + 2, py + 1, zr, 0, 0, 3);
                putLate(c, jx - 1, py + 1, jz + 1, 0, 0, 3);
                putLate(c, jx, py + 1, jz - 1, 0, 0, 3);
                for (int k = 0; k < 10; k++) putLate(c, bx[8] + 1, py + 1, pz + 1 + 2 * k, 0, 0, 3);
            }
        }
        // the player and the first jukebox: the 12 discs
        int d = (i - 10) / 6;
        if (i >= 10 && d < 12) {
            int ph = (i - 10) % 6;
            if (ph == 0) give(c, 0, 2256 + d, 1, 0);
            if (ph == 1) click(i, jx, py, jz, 1);
            if (ph == 4) click(i, jx, py, jz, 1);
        }
        // more items for the hoppers
        if (i == 90) {
            int z = zr;
            cont(c, bx[0] + 2, py + 2, z, 4, 372, 5, 0);
            cont(c, bx[1] + 3 - 1, py + 1, z, 5, 374, 3, 0);
            cont(c, bx[4] + 2, py + 3, z, 7, 388, 3, 0);
        }
        runPlan(c);
        if (i == 100 || i == 190) saveRegion(c);
        // everything is broken, one block per tick
        if (i == 120) {
            int z = zr;
            brk(bx[0] + 2, py, z);
            brk(bx[0] + 2, py + 1, z);
            brk(bx[0] + 2, py + 2, z);
            brk(bx[1] + 3, py, z);
            brk(bx[1] + 2, py, z);
            brk(bx[1] + 2, py + 1, z);
            brk(bx[2] + 2, py + 1, z);
            brk(bx[2] + 2, py, z);
            brk(bx[2] + 2, py - 1, z);
            brk(jx, py, jz);
            brk(jx, py, jz + 1);
            brk(jx, py, jz + 2);
            brk(jx, py + 1, jz + 2);
            brk(jx, py, jz - 1);
            brk(jx - 1, py, jz + 1);
            brk(bx[4] + 2, py + 1, z);
            brk(bx[4] + 2, py + 2, z);
            brk(bx[4] + 2, py, z);
            brk(bx[4] + 2, py + 3, z);
            brk(bx[4] + 2, py - 1, z);
            brk(bx[5] + 2, py, z);
            brk(bx[5] + 2, py + 1, z);
            brk(bx[5] + 2, py + 2, z);
            brk(bx[5] + 2, py - 1, z + 4);
            brk(bx[5] + 2, py, z + 4);
            brk(bx[5] + 2, py + 1, z + 4);
            brk(bx[6] + 2, py, z);
            brk(bx[6] + 2, py + 1, z);
            brk(bx[6] + 2, py - 1, z);
            brk(bx[6] + 1, py, z);
            brk(bx[7] + 3, py, z);
            brk(bx[7] + 2, py, z);
            brk(bx[7] + 3, py + 1, z);
            brk(bx[9] + 2, py + 2, z);
            brk(bx[9] + 2, py + 1, z);
            brk(bx[9] + 2, py, z);
            brk(bx[9] + 2, py - 1, z);
            brk(bx[9] + 2, py - 2, z);
            brk(bx[9] + 2, py + 1, z + 4);
            brk(bx[9] + 2, py, z + 4);
            brk(bx[9] + 3, py, z + 4);
            brk(bx[9] + 3, py - 1, z + 4);
            for (int k = 0; k < 10; k++) brk(bx[8] + 2, py, pz + 1 + 2 * k);
            for (int k = 0; k < 10; k++) brk(bx[8] + 1, py, pz + 1 + 2 * k);
        }
        if (i >= 121 && i - 121 < breaks.size()) {
            int[] b = breaks.get(i - 121);
            putLate(c, b[0], b[1], b[2], 0, 0, 3);
        }
    }

    /** The chunks that hold the lanes. */
    void saveRegion(Ctx c) throws Exception {
        for (int cx = (px - 22) >> 4; cx <= (px + 44) >> 4; cx++) {
            for (int cz = (pz - 1) >> 4; cz <= (pz + 22) >> 4; cz++) saveCartChunk(c, cx, cz);
        }
    }
}
