package oracle;

import net.minecraft.inventory.Inventory;
import net.minecraft.item.ItemStack;

/**
 * Variant "furnhop" (parity, user playtest 2026-10-30: "hoppers don't feed furnaces from the sides"): seven furnaces in a row, each fed
 * by one hopper from a different side, the hopper block's own contents (iron ore, coal, planks, an empty bucket, sand) pushed one item
 * at a time into {@code SidedInventory.getSlots(side)} of the furnace: from the west (facing east), the east, the north, the south,
 * from above (facing down) and from below (a hopper facing up, side 0: the bottom slots {2, 1}). Fuel goes into slot 1 from every
 * side but the top, ore only from above (the top slot), a refused item stays in the hopper. A seventh lane: a hopper from the west
 * into a furnace whose input and fuel slots are already stocked (merging up to the stack size). 80 ticks; the chunks with the lanes are
 * saved at 40 and 79 ({@code cartchunk}); records are those of {@link CartBase} / {@link StageMode}.
 */
final class ScenarioFurnhop extends CartBase {
    int[] bx = new int[7];
    int z;

    /** A stack in a slot of the container at (x, y, z), recorded as {@code cset i:tick x y z slot id count damage 0}. */
    void cont(Ctx c, int x, int y, int zz, int slot, int id, int count, int damage) {
        ((Inventory) c.world.getBlockEntity(x, y, zz)).setItem(slot, new ItemStack(id, count, damage));
        c.lines.add("cset i:" + c.i + " i:" + x + " i:" + y + " i:" + zz + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:0");
    }

    /** The five stacks of a feeding hopper. */
    void feed(Ctx c, int x, int y, int zz) {
        cont(c, x, y, zz, 0, 15, 3, 0);
        cont(c, x, y, zz, 1, 263, 4, 0);
        cont(c, x, y, zz, 2, 5, 3, 0);
        cont(c, x, y, zz, 3, 325, 1, 0);
        cont(c, x, y, zz, 4, 12, 2, 0);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = net.minecraft.util.math.MathHelper.floor(c.p.x);
            py = net.minecraft.util.math.MathHelper.floor(c.p.y);
            pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            z = pz + 3;
            for (int k = 0; k < 7; k++) bx[k] = px - 20 + 6 * k;
            fill(c, px - 22, py - 2, pz + 1, px + 22, py + 5, pz + 6, 0);
            fill(c, px - 22, py - 4, pz + 1, px + 22, py - 3, pz + 6, 1);
            // 0: west of the furnace, facing east
            put(c, bx[0] + 2, py, z, 61, 2);
            put(c, bx[0] + 1, py, z, 154, 5);
            // 1: east, facing west
            put(c, bx[1] + 2, py, z, 61, 2);
            put(c, bx[1] + 3, py, z, 154, 4);
            // 2: north, facing south
            put(c, bx[2] + 2, py, z, 61, 2);
            put(c, bx[2] + 2, py, z - 1, 154, 3);
            // 3: south, facing north
            put(c, bx[3] + 2, py, z, 61, 2);
            put(c, bx[3] + 2, py, z + 1, 154, 2);
            // 4: above, facing down
            put(c, bx[4] + 2, py, z, 61, 2);
            put(c, bx[4] + 2, py + 1, z, 154, 0);
            // 5: below, facing up
            put(c, bx[5] + 2, py, z, 61, 2);
            put(c, bx[5] + 2, py - 1, z, 154, 1);
            // 6: west, into a stocked furnace
            put(c, bx[6] + 2, py, z, 61, 2);
            put(c, bx[6] + 1, py, z, 154, 5);
        }
        if (i == 3) {
            feed(c, bx[0] + 1, py, z);
            feed(c, bx[1] + 3, py, z);
            feed(c, bx[2] + 2, py, z - 1);
            feed(c, bx[3] + 2, py, z + 1);
            feed(c, bx[4] + 2, py + 1, z);
            feed(c, bx[5] + 2, py - 1, z);
            feed(c, bx[6] + 1, py, z);
            cont(c, bx[6] + 2, py, z, 0, 15, 60, 0);
            cont(c, bx[6] + 2, py, z, 1, 263, 62, 0);
        }
        if (i == 40 || i == 79) {
            for (int cx = (px - 22) >> 4; cx <= (px + 22) >> 4; cx++) {
                for (int cz = (pz + 1) >> 4; cz <= (pz + 6) >> 4; cz++) saveCartChunk(c, cx, cz);
            }
        }
    }
}
