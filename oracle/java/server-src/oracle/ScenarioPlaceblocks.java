package oracle;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "placeblocks" (D135, part I; "place" is PlayerProbe's D92 variant): the player right-clicks with a block item on a block face, one entry per tick pair.
 * Every block id the Rust port now accepts in {@code BlockItem.useOn} is placed: the plain blocks, the subtype items
 * (planks, sandstone, wool, monster eggs, stone bricks, cobblestone walls, stained clay, carpets, saplings, tall grass,
 * flowers with two damages each), the liquids last.
 *
 * <p>Placement modes ({@code ENTRIES[k][3]}): 0 a cell of the stone floor (grass, dirt, farmland or stone under it, the
 * sapling and the flowers soil-checked), 1 the west face of a stone wall at x + 6 (the placement at x + 5), 2 a click on a
 * tall grass block itself on grass (replaced), 3 an occupied cell (refused), 4 a carpet over air: the cell under it is air and the
 * click is on the east face of a stone at x - 6 (refused). The cells of modes 0, 2 and 3 are the free cells of a 17 x 17
 * box around the player, nearest first; each clicked block is within 7 of the feet (the server accepts a placement whose
 * clicked block's centre is within 8: the squared distance is below 64), checked by {@link #click}.
 *
 * <p>Every block set is recorded as {@code put i:x i:y i:z i:id i:meta} (and {@code fill}) at tick 2, in order; the held
 * stack of each placement as {@code held i:tick i:id i:size i:meta} (the selected slot 0 is set at that tick). The Rust
 * test sets the same blocks at i == 2 and the same held stacks at their ticks. The placements at y 254 / 255 are not
 * covered: the feet would have to be at y 246 or higher (no teleport in the probe).
 */
final class ScenarioPlaceblocks extends Scenario {
    /** {id, meta, floor id (1 stone: none to place), mode}: see the class comment. */
    static final int[][] ENTRIES = {
        {1, 0, 1, 0}, {2, 0, 1, 0}, {3, 0, 1, 0}, {4, 0, 1, 0}, {7, 0, 1, 0}, {12, 0, 1, 0}, {13, 0, 1, 0},
        {14, 0, 1, 0}, {15, 0, 1, 0}, {16, 0, 1, 0}, {19, 0, 1, 0}, {20, 0, 1, 0}, {21, 0, 1, 0}, {22, 0, 1, 0},
        {30, 0, 1, 0}, {41, 0, 1, 0}, {42, 0, 1, 0}, {46, 0, 1, 0}, {47, 0, 1, 0}, {48, 0, 1, 0},
        {49, 0, 1, 0}, {56, 0, 1, 0}, {57, 0, 1, 0}, {58, 0, 1, 0}, {60, 0, 1, 0}, {73, 0, 1, 0}, {74, 0, 1, 0},
        {79, 0, 1, 0}, {80, 0, 1, 0}, {82, 0, 1, 0}, {87, 0, 1, 0}, {88, 0, 1, 0}, {99, 0, 1, 0},
        {100, 0, 1, 0}, {101, 0, 1, 0}, {102, 0, 1, 0}, {103, 0, 1, 0}, {110, 0, 1, 0}, {112, 0, 1, 0},
        {85, 0, 1, 0}, {113, 0, 1, 0}, {121, 0, 1, 0}, {122, 0, 1, 0}, {123, 0, 1, 0}, {124, 0, 1, 0}, {129, 0, 1, 0},
        {132, 0, 1, 0}, {133, 0, 1, 0}, {152, 0, 1, 0}, {153, 0, 1, 0}, {172, 0, 1, 0}, {173, 0, 1, 0},
        {5, 0, 1, 0}, {5, 3, 1, 0}, {24, 0, 1, 0}, {24, 2, 1, 0}, {35, 0, 1, 0}, {97, 0, 1, 0},
        {97, 2, 1, 0}, {98, 0, 1, 0}, {98, 3, 1, 0}, {139, 0, 1, 0}, {139, 1, 1, 0}, {159, 0, 1, 0}, {159, 11, 1, 0},
        {171, 0, 1, 0}, {171, 7, 1, 0},
        {38, 0, 1, 0}, {1, 0, 1, 3}, {1, 0, 1, 2}, {35, 5, 1, 2},
        {6, 0, 2, 0}, {6, 2, 2, 0}, {6, 0, 1, 0}, {6, 0, 60, 0},
        {31, 1, 2, 0}, {31, 2, 3, 0}, {37, 0, 2, 0}, {38, 0, 3, 0}, {37, 0, 1, 0},
        {8, 0, 1, 0}, {9, 0, 1, 0}, {10, 0, 1, 0}, {11, 0, 1, 0},
        // the wall's side (x + 6) and the carpets over air (x - 6): mode 1 and mode 4, the rest of their blocks are stone
        {45, 0, 1, 1}, {89, 0, 1, 1}, {35, 14, 1, 1},
        {171, 0, 0, 4}, {171, 7, 0, 4},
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

    /** The squared distance from the feet to the centre of a block (PlayerInteract: getDistanceSq of the clicked block). */
    static double dist2(Ctx c, int x, int y, int z) {
        double dx = x + 0.5 - c.p.x, dy = y + 0.5 - c.p.y, dz = z + 0.5 - c.p.z;
        return dx * dx + dy * dy + dz * dz;
    }

    /** The click of entry k on the face of block (x, y, z); the clicked block must be within reach (below 64). */
    void click(Ctx c, int k, int x, int y, int z, int face) {
        if (dist2(c, x, y, z) >= 64.0) throw new IllegalStateException("entry " + k + " out of reach");
        clickX[k] = x;
        clickY[k] = y;
        clickZ[k] = z;
        clickFace[k] = face;
    }

    /** The stage: an air box with a stone floor, the cells of every entry (floors, the walls, tall grass, stone). */
    void stage(Ctx c) {
        int n = ENTRIES.length;
        clickX = new int[n];
        clickY = new int[n];
        clickZ = new int[n];
        clickFace = new int[n];
        fill(c, px - 8, py, pz - 8, px + 8, py + 2, pz + 8, 0);
        fill(c, px - 8, py - 1, pz - 8, px + 8, py - 1, pz + 8, 1);
        // the reserved cells: the wall's placements (x + 5) and walls (x + 6); the carpets' placements (x - 5) and clicked stones (x - 6)
        Set<String> taken = new HashSet<String>();
        for (int z = -1; z <= 1; z++) {
            taken.add((px + 5) + "," + (pz + z));
            taken.add((px + 6) + "," + (pz + z));
        }
        for (int z = -1; z <= 1; z += 2) {
            taken.add((px - 5) + "," + (pz + z));
            taken.add((px - 6) + "," + (pz + z));
        }
        // the other cells of the box, nearest first (a stable sort: the same order on every run)
        List<double[]> cells = new ArrayList<double[]>();
        for (int dx = -8; dx <= 8; dx++) for (int dz = -8; dz <= 8; dz++) {
            int x = px + dx, z = pz + dz;
            if (dx == 0 && dz == 0) continue;
            if (taken.contains(x + "," + z)) continue;
            double d2 = dist2(c, x, py - 1, z);
            if (d2 < 49.0) cells.add(new double[]{x, z, d2});
        }
        Collections.sort(cells, new Comparator<double[]>() {
            public int compare(double[] a, double[] b) {
                return Double.compare(a[2], b[2]);
            }
        });
        int grid = 0, wall = 0, carpet = 0;
        for (int k = 0; k < n; k++) {
            int[] e = ENTRIES[k];
            if (e[3] == 1) {
                int x = px + 6, z = pz - 1 + wall++;
                put(c, x, py, z, 1, 0);
                click(c, k, x, py, z, 4);
                continue;
            }
            if (e[3] == 4) {
                int x = px - 6, z = pz - 1 + 2 * carpet++;
                put(c, x + 1, py - 1, z, 0, 0);
                put(c, x, py, z, 1, 0);
                click(c, k, x, py, z, 5);
                continue;
            }
            double[] cell = cells.get(grid++);
            int x = (int) cell[0], z = (int) cell[1];
            if (e[3] == 0) {
                if (e[2] != 1) put(c, x, py - 1, z, e[2], 0);
                click(c, k, x, py - 1, z, 1);
            } else if (e[3] == 2) {
                // grass under the tall grass: a neighbour update would break it on a stone floor (then the click is not on it)
                put(c, x, py - 1, z, 2, 0);
                put(c, x, py, z, 31, 1);
                click(c, k, x, py, z, 1);
            } else {
                put(c, x, py, z, 1, 0);
                click(c, k, x, py - 1, z, 1);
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
