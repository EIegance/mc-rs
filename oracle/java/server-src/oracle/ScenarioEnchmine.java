package oracle;

import net.minecraft.block.Block;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "enchmine" (D187): a survival player mines with enchanted tools. Slot 0 an iron pickaxe with silk touch (stone,
 * grass, dirt, ice, glass, glowstone, ores, an ender chest, a double slab, a quartz pillar, an infested block, mycelium,
 * clay, melon, a glass pane, a spawner), slot 1 an iron pickaxe with fortune III (ores), slot 2 a diamond pickaxe with
 * efficiency V and unbreaking III, slot 3 an iron shovel with fortune II (gravel, glowstone, clay, melons), slot 4 a diamond
 * axe with efficiency V (stone, the wrong tool, planks, a log, a bookshelf), slot 5 an iron hoe with fortune III (ripe
 * crops, nether wart, tall grass), slot 6 an iron sword with fortune III (leaves), slot 7 an iron sword with silk touch
 * (a cobweb). The mining is driven live: for each block the slot is selected, the real {@code getMiningSpeed} is asked
 * and the finish action is sent when the progress will have reached 0.7. A second player watches from 40.
 */
final class ScenarioEnchmine extends StageBase {
    /** {x offset, layer (0 at the player's feet level, 1 and 2 above), row (z + row), slot, id, meta}. */
    final java.util.List<int[]> cells = new java.util.ArrayList<int[]>();
    int idx, phase, nextTick;
    int mx, my, mz, mid;

    void cell(int x, int layer, int row, int slot, int id, int meta) {
        cells.add(new int[]{x, layer, row, slot, id, meta});
    }

    void buildCells() {
        // layer 2: 28 leaves (metadata 4: no decay) for the fortune III sword, mined first (the chances of the sapling and
        // the apple change with fortune)
        for (int row = 1; row <= 4; row++) for (int k = 0; k < 7; k++) cell(k - 3, 2, row, 6, 18, 4);
        // layer 1, row 1 and 2: silk touch
        int[] r1 = {1, 2, 3, 79, 20, 89, 16};
        int[] r2 = {56, 21, 74, 73, 130, 43, 155};
        int[] m2 = {0, 0, 0, 0, 0, 1, 3};
        for (int k = 0; k < 7; k++) cell(k - 3, 1, 1, 0, r1[k], 0);
        for (int k = 0; k < 7; k++) cell(k - 3, 1, 2, 0, r2[k], m2[k]);
        // layer 1, row 3: efficiency V on a diamond pickaxe (dirt is not a pickaxe block: no efficiency)
        int[] r3 = {1, 4, 49, 15, 87, 24, 3};
        for (int k = 0; k < 7; k++) cell(k - 3, 1, 3, 2, r3[k], 0);
        // layer 1, row 4: efficiency V on a diamond axe (stone: the wrong tool), leaves with fortune, a cobweb with silk touch
        cell(-3, 1, 4, 4, 1, 0);
        cell(-2, 1, 4, 4, 5, 0);
        cell(-1, 1, 4, 4, 17, 1);
        cell(0, 1, 4, 4, 47, 0);
        cell(1, 1, 4, 6, 18, 4);
        cell(2, 1, 4, 6, 18, 4);
        cell(3, 1, 4, 7, 30, 0);
        // layer 0, row 1: silk touch
        int[] s1 = {110, 82, 103, 102, 52, 129};
        for (int k = 0; k < 6; k++) cell(k - 2, 0, 1, 0, s1[k], 0);
        // layer 0, row 2: fortune III on an iron pickaxe
        int[] f2 = {16, 16, 56, 56, 21, 73, 153};
        for (int k = 0; k < 7; k++) cell(k - 3, 0, 2, 1, f2[k], 0);
        // layer 0, row 3: fortune II on a shovel
        int[] f3 = {13, 13, 13, 89, 82, 103, 103};
        for (int k = 0; k < 7; k++) cell(k - 3, 0, 3, 3, f3[k], 0);
        // layer 0, row 4: fortune III on a hoe (ripe crops, nether wart, tall grass)
        int[] f4 = {59, 59, 142, 142, 141, 115, 31};
        int[] fm = {7, 7, 7, 7, 7, 3, 1};
        for (int k = 0; k < 7; k++) cell(k - 3, 0, 4, 5, f4[k], fm[k]);
        // last: an infested cobblestone with silk touch (a silverfish comes out whatever the tool; it kills the player
        // some 400 ticks later, which the scenario does not wait for)
        cell(-3, 0, 1, 0, 97, 1);
        // and the infested stone and stone brick (the silk touch drops of the other two variants)
        cell(-3, 1, 0, 0, 97, 0);
        cell(3, 1, 0, 0, 97, 2);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            give(c, 0, 257, 1, 0, 33, 1);
            give(c, 1, 257, 1, 0, 35, 3);
            give(c, 2, 278, 1, 0, 32, 5, 34, 3);
            give(c, 3, 256, 1, 0, 35, 2);
            give(c, 4, 279, 1, 0, 32, 5);
            give(c, 5, 292, 1, 0, 35, 3);
            give(c, 6, 267, 1, 0, 35, 3);
            give(c, 7, 267, 1, 0, 33, 1);
            clearStage(c);
            buildCells();
            // the floors: farmland under the crops, soul sand under the nether wart, grass under the tall grass
            for (int k = 0; k < 7; k++) {
                int floor = k < 5 ? 60 : (k == 5 ? 88 : 2);
                put(c, px - 3 + k, py - 1, pz + 4, floor, 0);
            }
            for (int[] e : cells) put(c, px + e[0], py + e[1], pz + e[2], e[4], e[5]);
            nextTick = 6;
        }
        if (c.i < 2 || idx >= cells.size() || c.i < nextTick) return;
        int[] e = cells.get(idx);
        if (phase == 0) {
            if (c.p.inventory.selectedSlot != e[3]) {
                selectSlot(c, e[3]);
                phase = 1;
                nextTick = c.i + 1;
            } else {
                phase = 1;
            }
        }
        if (phase == 1 && c.i >= nextTick) {
            int x = px + e[0], y = py + e[1], z = pz + e[2];
            // the block there may have changed since the stage was built (a neighbour's drop...)
            int id = c.world.getBlock(x, y, z);
            if (id != 0) {
                float speed = Block.BY_ID[id].getMiningSpeed(c.p, c.world, x, y, z);
                PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, x, y, z, 1));
                int wait = 2;
                if (speed < 1.0F) {
                    int d = (int) Math.ceil(0.7F / speed);
                    PlayerProbe.queue(c.conn, c.lines, c.i + d, PlayerProbe.hand(2, x, y, z, 1));
                    wait = d + 3;
                }
                c.lines.add("mined i:" + c.i + " i:" + id + " f:" + Integer.toHexString(Float.floatToRawIntBits(speed)));
                nextTick = c.i + wait;
            } else {
                nextTick = c.i + 1;
            }
            idx++;
            phase = 0;
        }
    }
}
