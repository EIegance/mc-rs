package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "placeblocks" (D135, part I; "place" is PlayerProbe's D92 variant): the player right-clicks with a block item on a block face, one entry per tick pair.
 * Every block id the Rust port now accepts in {@code BlockItem.useOn} is placed: the plain blocks, the subtype items
 * (planks, sandstone, wool, monster eggs, stone bricks, cobblestone walls, stained clay, carpets, saplings, tall grass,
 * flowers with two damages each), the liquids last. Placements are on the top face of a stone floor (a grid of cells
 * from x - 8 to x + 7), on the west face of a stone wall (x + 9, the cell x + 8), onto a tall grass block (replaced),
 * onto an occupied cell (refused), and a sapling and a flower on stone (refused: soil), on grass, dirt and farmland.
 *
 * <p>Every block set is recorded as {@code put i:x i:y i:z i:id i:meta} (and {@code fill}) at tick 2, in order; the held
 * stack of each placement as {@code held i:tick i:id i:size i:meta} (the selected slot 0 is set at that tick). The Rust
 * test sets the same blocks at i == 2 and the same held stacks at their ticks.
 */
final class ScenarioPlaceblocks extends Scenario {
    /** {id, meta, floor id, mode}: mode 0 a floor cell, 1 the east wall's side, 2 onto a tall grass block, 3 occupied. */
    static final int[][] ENTRIES = {
        {1, 0, 1, 0}, {2, 0, 1, 0}, {3, 0, 1, 0}, {4, 0, 1, 0}, {7, 0, 1, 0}, {12, 0, 1, 0}, {13, 0, 1, 0},
        {14, 0, 1, 0}, {15, 0, 1, 0}, {16, 0, 1, 0}, {19, 0, 1, 0}, {20, 0, 1, 0}, {21, 0, 1, 0}, {22, 0, 1, 0},
        {30, 0, 1, 0}, {41, 0, 1, 0}, {42, 0, 1, 0}, {45, 0, 1, 1}, {46, 0, 1, 0}, {47, 0, 1, 0}, {48, 0, 1, 0},
        {49, 0, 1, 0}, {56, 0, 1, 0}, {57, 0, 1, 0}, {58, 0, 1, 0}, {60, 0, 1, 0}, {73, 0, 1, 0}, {74, 0, 1, 0},
        {79, 0, 1, 0}, {80, 0, 1, 0}, {82, 0, 1, 0}, {87, 0, 1, 0}, {88, 0, 1, 0}, {89, 0, 1, 1}, {99, 0, 1, 0},
        {100, 0, 1, 0}, {101, 0, 1, 0}, {102, 0, 1, 0}, {103, 0, 1, 0}, {110, 0, 1, 0}, {112, 0, 1, 0},
        {85, 0, 1, 0}, {113, 0, 1, 0}, {121, 0, 1, 0}, {122, 0, 1, 0}, {123, 0, 1, 0}, {124, 0, 1, 0}, {129, 0, 1, 0},
        {132, 0, 1, 0}, {133, 0, 1, 0}, {152, 0, 1, 0}, {153, 0, 1, 0}, {172, 0, 1, 0}, {173, 0, 1, 0},
        {5, 0, 1, 0}, {5, 3, 1, 0}, {24, 0, 1, 0}, {24, 2, 1, 0}, {35, 0, 1, 0}, {35, 14, 1, 1}, {97, 0, 1, 0},
        {97, 2, 1, 0}, {98, 0, 1, 0}, {98, 3, 1, 0}, {139, 0, 1, 0}, {139, 1, 1, 0}, {159, 0, 1, 0}, {159, 11, 1, 0},
        {171, 0, 1, 0}, {171, 7, 1, 0},
        {1, 0, 1, 3}, {1, 0, 1, 2},
        {6, 0, 2, 0}, {6, 2, 2, 0}, {6, 0, 1, 0},
        {31, 1, 2, 0}, {31, 2, 3, 0}, {37, 0, 2, 0}, {38, 0, 3, 0}, {37, 0, 1, 0},
        {8, 0, 1, 0}, {9, 0, 1, 0}, {10, 0, 1, 0}, {11, 0, 1, 0},
    };

    int px, py, pz;
    int[] clickX, clickY, clickZ, clickFace;

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    /** The stage: an air box with a stone floor, the cells of every entry (floors, the wall, tall grass, stone). */
    void stage(Ctx c) {
        int n = ENTRIES.length;
        clickX = new int[n];
        clickY = new int[n];
        clickZ = new int[n];
        clickFace = new int[n];
        fill(c, px - 9, py, pz + 1, px + 9, py + 2, pz + 8, 0);
        fill(c, px - 9, py - 1, pz + 1, px + 9, py - 1, pz + 8, 1);
        int grid = 0, side = 0;
        for (int k = 0; k < n; k++) {
            int[] e = ENTRIES[k];
            if (e[3] == 1) {
                int z = pz + 1 + side++;
                put(c, px + 9, py, z, 1, 0);
                clickX[k] = px + 9;
                clickY[k] = py;
                clickZ[k] = z;
                clickFace[k] = 4;
                continue;
            }
            int x = px - 8 + grid % 16, z = pz + 1 + grid / 16;
            grid++;
            if (e[3] == 0) {
                if (e[2] != 1) put(c, x, py - 1, z, e[2], 0);
                clickX[k] = x;
                clickY[k] = py - 1;
                clickZ[k] = z;
                clickFace[k] = 1;
            } else if (e[3] == 2) {
                put(c, x, py, z, 31, 1);
                clickX[k] = x;
                clickY[k] = py;
                clickZ[k] = z;
                clickFace[k] = 1;
            } else {
                put(c, x, py, z, 1, 0);
                clickX[k] = x;
                clickY[k] = py - 1;
                clickZ[k] = z;
                clickFace[k] = 1;
            }
        }
    }

    /** The held stack set at tick i and the right-click on the entry's face (the packet carries the held stack). */
    void place(Ctx c, int k) throws Exception {
        int[] e = ENTRIES[k];
        c.p.inventory.items[0] = new ItemStack(e[0], 64, e[1]);
        c.lines.add("held i:" + c.i + " i:" + e[0] + " i:64 i:" + e[1]);
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(clickX[k], clickY[k], clickZ[k], clickFace[k], e[0], 64, e[1], 0.5F, 0.5F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            stage(c);
        }
        if (c.i < 3) return;
        // entry k at tick 3 + 2k
        int d = c.i - 3;
        if (d % 2 == 0 && d / 2 < ENTRIES.length) place(c, d / 2);
    }
}
