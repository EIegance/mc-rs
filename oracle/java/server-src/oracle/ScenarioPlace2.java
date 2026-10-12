package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "place2" (D138, block placement part II): the oriented and special blocks. The player right-clicks with a block
 * item on a face of a block, a few entries per wave; every entry is an {@link E}: the item and damage, the clicked face,
 * the player's yaw (an Angles packet sent first), the hit y fraction, and the stage around its cell (extra blocks).
 *
 * <p>The player stands still at (px, py, pz). A wave uses up to 13 cells (a cell is a 3 x 3 square, 5 x 5 for a "big"
 * entry) at fixed offsets from the player, all within reach. At the wave's first tick the cells are reset (air from py to
 * py + 3, stone at py - 2 and py - 1) and staged (the clicked block, the extras); entry k of the wave right-clicks at
 * the wave's tick + 1 + 2k. Every block set is recorded as {@code put i:tick i:x i:y i:z i:id i:meta} (and {@code fill
 * i:tick ...}) and applied by the Rust test at that tick, in order; the held stack as {@code held i:tick i:id i:size
 * i:meta}.
 */
final class ScenarioPlace2 extends Scenario {
    /** One right-click. P is the placement cell (cx, py + lvl, cz); the clicked block is P - face direction unless at() is set. */
    static final class E {
        int item, dmg, face, lvl;
        float yaw, hy = 0.5F;
        int[] ex = new int[0];
        int[] tgt;
        boolean reuse, wave, big;
        E(int item, int dmg, int face) {
            this.item = item;
            this.dmg = dmg;
            this.face = face;
        }
        E yaw(float y) { yaw = y; return this; }
        E hy(float h) { hy = h; return this; }
        E ex(int... e) { ex = e; return this; }
        E at(int dx, int dy, int dz) { tgt = new int[]{dx, dy, dz}; return this; }
        E reuse() { reuse = true; return this; }
        E wave() { wave = true; return this; }
        E big() { big = true; return this; }
        E lvl(int l) { lvl = l; return this; }
    }

    static E e(int item, int dmg, int face) {
        return new E(item, dmg, face);
    }

    static final int[][] CELLS = {{0, 2}, {3, 2}, {-3, 2}, {6, 2}, {-6, 2}, {0, -3}, {3, -3}, {-3, -3}, {6, -3}, {-6, -3}, {0, 5}, {3, 5}, {-3, 5}};
    static final int[][] DIR = {{0, -1, 0}, {0, 1, 0}, {0, 0, -1}, {0, 0, 1}, {-1, 0, 0}, {1, 0, 0}};
    static final int SLOTS = 14;

    /** A closed cell: stone above and on four sides of P (no light), plus the given extras. */
    static final int[] DARK = {0, 1, 0, 1, 0, 1, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0, -1, 1, 0};

    static int[] dark(int... more) {
        int[] r = new int[DARK.length + more.length];
        System.arraycopy(DARK, 0, r, 0, DARK.length);
        System.arraycopy(more, 0, r, DARK.length, more.length);
        return r;
    }

    static List<E> entries() {
        List<E> l = new ArrayList<E>();
        // ---- logs, hay, quartz: the axis from the face | the variant
        l.add(e(17, 0, 1)); l.add(e(17, 1, 2)); l.add(e(17, 2, 4)); l.add(e(17, 3, 3)); l.add(e(17, 0, 5)); l.add(e(17, 1, 0));
        l.add(e(170, 0, 1)); l.add(e(170, 0, 3)); l.add(e(170, 0, 5));
        l.add(e(155, 0, 1)); l.add(e(155, 1, 1)); l.add(e(155, 2, 1)); l.add(e(155, 2, 2)); l.add(e(155, 2, 4)); l.add(e(155, 2, 0));
        // ---- torches: floor, the four walls, the ceiling (refused face, floor found by onAdded), glass, fence, slab (refused)
        l.add(e(50, 0, 1)); l.add(e(50, 0, 2)); l.add(e(50, 0, 3)); l.add(e(50, 0, 4)); l.add(e(50, 0, 5)); l.add(e(50, 0, 0));
        l.add(e(50, 0, 1).ex(0, -1, 0, 20, 0)); l.add(e(50, 0, 1).ex(0, -1, 0, 139, 0)); l.add(e(50, 0, 1).ex(0, -1, 0, 44, 0));
        l.add(e(50, 0, 2).ex(0, -1, 0, 0, 0));
        l.add(e(76, 0, 1)); l.add(e(76, 0, 2)); l.add(e(76, 0, 3)); l.add(e(76, 0, 4)); l.add(e(76, 0, 5));
        l.add(e(75, 0, 1)); l.add(e(75, 0, 3));
        // ---- ladders
        l.add(e(65, 0, 2)); l.add(e(65, 0, 3)); l.add(e(65, 0, 4)); l.add(e(65, 0, 5));
        l.add(e(65, 0, 1).ex(0, 0, 1, 1, 0, -1, 0, 0, 1, 0)); l.add(e(65, 0, 1)); l.add(e(65, 0, 0).ex(1, 0, 0, 1, 0));
        // ---- levers
        l.add(e(69, 0, 0)); l.add(e(69, 0, 1).yaw(0)); l.add(e(69, 0, 1).yaw(90)); l.add(e(69, 0, 0).yaw(90));
        l.add(e(69, 0, 2)); l.add(e(69, 0, 3)); l.add(e(69, 0, 4)); l.add(e(69, 0, 5));
        // ---- buttons
        l.add(e(77, 0, 2)); l.add(e(77, 0, 3)); l.add(e(77, 0, 4)); l.add(e(77, 0, 5)); l.add(e(77, 0, 1)); l.add(e(143, 0, 2));
        l.add(e(143, 0, 4)); l.add(e(143, 0, 0));
        // ---- stairs
        l.add(e(53, 0, 1).yaw(0)); l.add(e(53, 0, 1).yaw(90)); l.add(e(53, 0, 1).yaw(180)); l.add(e(53, 0, 1).yaw(270));
        l.add(e(53, 0, 0).yaw(0)); l.add(e(53, 0, 2).hy(0.75F).yaw(90)); l.add(e(53, 0, 3).hy(0.25F).yaw(180));
        l.add(e(53, 0, 4).hy(0.5F).yaw(270)); l.add(e(53, 0, 1).yaw(44.9F)); l.add(e(53, 0, 1).yaw(45.1F)); l.add(e(53, 0, 1).yaw(-45.2F));
        l.add(e(67, 0, 1).yaw(0)); l.add(e(108, 0, 1).yaw(90)); l.add(e(109, 0, 5).hy(0.9F).yaw(180)); l.add(e(114, 0, 1).yaw(270));
        l.add(e(128, 0, 1).yaw(0)); l.add(e(134, 0, 1).yaw(90)); l.add(e(135, 0, 1).yaw(180)); l.add(e(136, 0, 1).yaw(270));
        l.add(e(156, 0, 1).yaw(0));
        // ---- slabs and double slabs
        for (int d = 0; d < 8; d++) l.add(e(44, d, 1));
        l.add(e(44, 0, 0)); l.add(e(44, 0, 2).hy(0.75F)); l.add(e(44, 0, 2).hy(0.25F));
        l.add(e(44, 0, 1).ex(0, -1, 0, 44, 0));
        l.add(e(44, 0, 0).ex(0, 1, 0, 44, 8));
        l.add(e(44, 1, 1).ex(0, -1, 0, 44, 0));
        l.add(e(44, 0, 1).ex(0, 0, 0, 44, 0));
        l.add(e(44, 0, 4).at(2, 0, 0).ex(1, 0, 0, 44, 0, 2, 0, 0, 1, 0).big());
        l.add(e(44, 0, 1).ex(0, -1, 0, 44, 8));
        l.add(e(43, 0, 1)); l.add(e(125, 0, 1));
        l.add(e(126, 0, 1)); l.add(e(126, 2, 1)); l.add(e(126, 5, 1)); l.add(e(126, 0, 1).ex(0, -1, 0, 126, 0)); l.add(e(126, 0, 0));
        // ---- pumpkins, furnaces
        l.add(e(86, 0, 1).yaw(0)); l.add(e(86, 0, 1).yaw(90)); l.add(e(86, 0, 1).yaw(180)); l.add(e(86, 0, 1).yaw(270));
        l.add(e(91, 0, 1).yaw(0)); l.add(e(91, 0, 1).yaw(135)); l.add(e(86, 0, 1).ex(0, -1, 0, 20, 0));
        l.add(e(61, 0, 1).yaw(0)); l.add(e(61, 0, 1).yaw(90)); l.add(e(61, 0, 1).yaw(180)); l.add(e(61, 0, 1).yaw(270));
        // ---- chests: a pair along x (the partner's facing), a third refused, a pair along z, trapped chests
        l.add(e(54, 0, 1).yaw(0).big()); l.add(e(54, 0, 1).yaw(0).reuse().at(1, -1, 0)); l.add(e(54, 0, 1).reuse().at(2, -1, 0));
        l.add(e(54, 0, 1).yaw(90).big()); l.add(e(54, 0, 1).yaw(180).reuse().at(1, -1, 0));
        l.add(e(54, 0, 1).yaw(180)); l.add(e(54, 0, 1).yaw(90).reuse().at(0, -1, 1));
        l.add(e(54, 0, 1).yaw(270));
        l.add(e(146, 0, 1).yaw(270).big()); l.add(e(146, 0, 1).yaw(270).reuse().at(1, -1, 0));
        // ---- dispensers, droppers: from the player (up and down when near), pistons
        l.add(e(23, 0, 1).lvl(-1).ex(0, -1, 0, 0, 0).wave());
        l.add(e(23, 0, 1).yaw(0)); l.add(e(23, 0, 1).yaw(90)); l.add(e(23, 0, 1).yaw(180)); l.add(e(23, 0, 1).yaw(270));
        l.add(e(158, 0, 1).yaw(0)); l.add(e(158, 0, 1).yaw(90));
        l.add(e(23, 0, 1).lvl(2).ex(0, 1, 0, 1, 0).wave());
        l.add(e(158, 0, 1).yaw(180));
        l.add(e(33, 0, 1).yaw(0)); l.add(e(33, 0, 1).yaw(90)); l.add(e(33, 0, 1).yaw(180)); l.add(e(33, 0, 1).yaw(270));
        l.add(e(29, 0, 1).yaw(90)); l.add(e(29, 0, 1).yaw(180));
        l.add(e(33, 0, 1).lvl(-1).ex(0, -1, 0, 0, 0).wave());
        l.add(e(33, 0, 1).lvl(2).ex(0, 1, 0, 1, 0).wave());
        l.add(e(33, 0, 1).yaw(0).ex(-1, 0, 0, 152, 0));
        l.add(e(29, 0, 1).yaw(270).ex(0, 0, 1, 152, 0));
        // ---- hoppers: the facing from the face
        l.add(e(154, 0, 1)); l.add(e(154, 0, 0)); l.add(e(154, 0, 2)); l.add(e(154, 0, 3)); l.add(e(154, 0, 4)); l.add(e(154, 0, 5));
        // ---- plants with their own rules (part II, group 2)
        l.add(e(81, 0, 1).ex(0, -1, 0, 12, 0)); l.add(e(81, 0, 1)); l.add(e(81, 0, 1).ex(0, -1, 0, 12, 0, 1, 0, 0, 1, 0));
        l.add(e(81, 0, 1).ex(0, -1, 0, 81, 0));
        l.add(e(338, 0, 1).ex(0, -1, 0, 2, 0, 1, -1, 0, 9, 0)); l.add(e(338, 0, 1).ex(0, -1, 0, 12, 0, 0, -1, 1, 9, 0)); l.add(e(338, 0, 1));
        l.add(e(338, 0, 1).ex(0, -1, 0, 3, 0)); l.add(e(338, 0, 1).ex(0, -1, 0, 83, 0));
        l.add(e(32, 0, 1).ex(0, -1, 0, 12, 0)); l.add(e(32, 0, 1)); l.add(e(32, 0, 1).ex(0, -1, 0, 3, 0));
        l.add(e(39, 0, 1)); l.add(e(40, 0, 1).ex(DARK)); l.add(e(39, 0, 1).ex(DARK)); l.add(e(39, 0, 1).ex(dark(0, -1, 0, 20, 0)));
        l.add(e(40, 0, 1).ex(0, -1, 0, 110, 0)); l.add(e(40, 0, 1).ex(dark(0, -1, 0, 110, 0)));
        l.add(e(106, 0, 2)); l.add(e(106, 0, 3)); l.add(e(106, 0, 4)); l.add(e(106, 0, 5)); l.add(e(106, 0, 1)); l.add(e(106, 0, 1).ex(0, 1, 0, 1, 0));
        l.add(e(106, 0, 0)); l.add(e(106, 0, 2).at(0, 0, 1).ex(0, 0, 2, 1, 0, 0, 0, 1, 106, 1).big());
        l.add(e(78, 0, 1)); l.add(e(78, 3, 1)); l.add(e(78, 0, 1).ex(0, -1, 0, 20, 0)); l.add(e(78, 0, 1).ex(0, -1, 0, 18, 0));
        l.add(e(78, 0, 1).ex(0, -1, 0, 78, 7)); l.add(e(78, 0, 2));
        l.add(e(78, 0, 1).at(0, 0, 0).ex(0, 0, 0, 78, 2)); l.add(e(78, 0, 1).at(0, 0, 0).ex(0, 0, 0, 78, 7)); l.add(e(78, 0, 1).at(0, 0, 0).ex(0, 0, 0, 78, 0));
        l.add(e(295, 0, 1).ex(0, -1, 0, 60, 0)); l.add(e(361, 0, 1).ex(0, -1, 0, 60, 0)); l.add(e(362, 0, 1).ex(0, -1, 0, 60, 0));
        l.add(e(391, 0, 1).ex(0, -1, 0, 60, 0)); l.add(e(392, 0, 1).ex(0, -1, 0, 60, 0)); l.add(e(372, 0, 1).ex(0, -1, 0, 88, 0));
        l.add(e(295, 0, 1)); l.add(e(295, 0, 2)); l.add(e(295, 0, 1).ex(0, -1, 0, 60, 0, 0, 0, 0, 1, 0)); l.add(e(372, 0, 1).ex(0, -1, 0, 60, 0));
        l.add(e(351, 3, 2).ex(0, 0, 1, 17, 3)); l.add(e(351, 3, 3).ex(0, 0, -1, 17, 3)); l.add(e(351, 3, 4).ex(1, 0, 0, 17, 3));
        l.add(e(351, 3, 5).ex(-1, 0, 0, 17, 3)); l.add(e(351, 3, 1).ex(0, -1, 0, 17, 3)); l.add(e(351, 3, 2).ex(0, 0, 1, 17, 0));
        l.add(e(351, 1, 2).ex(0, 0, 1, 17, 3)); l.add(e(351, 3, 2).ex(0, 0, 1, 17, 3, 0, 0, 0, 1, 0));
        l.add(e(111, 0, 1).ex(0, -1, 0, 9, 0)); l.add(e(111, 0, 1)); l.add(e(111, 0, 1).ex(0, -1, 0, 8, 0));
        // ---- rails, redstone, repeaters (part II, group 3)
        l.add(e(66, 0, 1)); l.add(e(27, 0, 1)); l.add(e(28, 0, 1)); l.add(e(157, 0, 1)); l.add(e(66, 0, 1).ex(0, -1, 0, 20, 0));
        l.add(e(66, 0, 1).ex(1, 0, 0, 66, 0)); l.add(e(27, 0, 1).ex(1, 0, 0, 66, 0, -1, 0, 0, 66, 0));
        l.add(e(331, 0, 1)); l.add(e(331, 0, 1).ex(0, -1, 0, 89, 0)); l.add(e(331, 0, 1).ex(0, -1, 0, 20, 0)); l.add(e(331, 0, 2));
        l.add(e(331, 0, 1).ex(1, 0, 0, 55, 0)); l.add(e(331, 0, 1).ex(-1, 0, 0, 152, 0));
        l.add(e(356, 0, 1).yaw(0)); l.add(e(356, 0, 1).yaw(90)); l.add(e(356, 0, 1).yaw(180)); l.add(e(356, 0, 1).yaw(270));
        l.add(e(356, 0, 1).yaw(0).ex(0, 0, 1, 152, 0, 0, 0, -1, 152, 0)); l.add(e(356, 0, 1).ex(0, -1, 0, 20, 0));
        l.add(e(404, 0, 1).yaw(0)); l.add(e(404, 0, 1).yaw(90)); l.add(e(404, 0, 1).yaw(90).ex(1, 0, 0, 152, 0, -1, 0, 0, 152, 0));
        l.add(e(354, 0, 1)); l.add(e(287, 0, 1)); l.add(e(287, 0, 2));
        // ---- cases the first mutants survived: a chest pair whose updateState and onPlaced facings differ, ladders on
        // ---- the other walls, sugar cane with water on the other sides
        l.add(e(54, 0, 1).yaw(0).big()); l.add(e(54, 0, 1).yaw(180).reuse().at(1, -1, 0));
        l.add(e(65, 0, 1).ex(0, 0, -1, 1, 0)); l.add(e(65, 0, 1).ex(1, 0, 0, 1, 0)); l.add(e(65, 0, 1).ex(-1, 0, 0, 1, 0));
        l.add(e(65, 0, 0).ex(0, 0, -1, 1, 0)); l.add(e(65, 0, 3).ex(1, 0, 0, 1, 0));
        l.add(e(338, 0, 1).ex(0, -1, 0, 2, 0, -1, -1, 0, 9, 0)); l.add(e(338, 0, 1).ex(0, -1, 0, 3, 0, 0, -1, -1, 9, 0));
        l.add(e(18, 0, 1)); l.add(e(18, 2, 1)); l.add(e(18, 3, 2));
        return l;
    }

    List<E> es;
    int px, py, pz;
    /** Per entry: wave, slot, the cell's x and z (absolute). */
    int[] wave, slot, cellX, cellZ;
    int waves;

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    /** Assign every entry its wave, slot and cell. */
    void plan() {
        es = entries();
        int n = es.size();
        wave = new int[n];
        slot = new int[n];
        cellX = new int[n];
        cellZ = new int[n];
        int w = 0, cell = 0, slots = 0;
        for (int k = 0; k < n; k++) {
            E e = es.get(k);
            if (!e.reuse) {
                int group = 1;
                while (k + group < n && es.get(k + group).reuse) group++;
                int need = e.big ? 2 : 1;
                if (k > 0 && (e.wave || cell + need > CELLS.length || slots + group > SLOTS)) {
                    w++;
                    cell = 0;
                    slots = 0;
                }
                cellX[k] = px + CELLS[cell][0];
                cellZ[k] = pz + CELLS[cell][1];
                cell += need;
            } else {
                cellX[k] = cellX[k - 1];
                cellZ[k] = cellZ[k - 1];
            }
            wave[k] = w;
            slot[k] = slots++;
        }
        waves = w + 1;
    }

    static int waveTick(int w) {
        return 3 + 30 * w;
    }

    /** The wave's reset and stage, at its first tick. */
    void stageWave(Ctx c, int w) {
        List<int[]> done = new ArrayList<int[]>();
        for (int k = 0; k < es.size(); k++) {
            if (wave[k] != w || es.get(k).reuse) continue;
            int cx = cellX[k], cz = cellZ[k];
            // the centre column first: a piston base goes before its head (a head removed over an extended base drops it,
            // which the Rust test cannot reproduce between ticks)
            fill(c, cx, py - 2, cz, cx, py + 3, cz, 0);
            fill(c, cx - 2, py, cz - 2, cx + 2, py + 3, cz + 2, 0);
            fill(c, cx - 2, py - 2, cz - 2, cx + 2, py - 1, cz + 2, 1);
        }
        for (int k = 0; k < es.size(); k++) {
            if (wave[k] != w) continue;
            E e = es.get(k);
            int cx = cellX[k], cz = cellZ[k], cy = py + e.lvl;
            if (e.tgt == null && e.face != 1) {
                int[] d = DIR[e.face];
                put(c, cx - d[0], cy - d[1], cz - d[2], 1, 0);
            }
            for (int j = 0; j + 4 < e.ex.length; j += 5) put(c, cx + e.ex[j], py + e.ex[j + 1], cz + e.ex[j + 2], e.ex[j + 3], e.ex[j + 4]);
        }
    }

    void click(Ctx c, int k) throws Exception {
        E e = es.get(k);
        int cx = cellX[k], cz = cellZ[k], cy = py + e.lvl;
        int tx, ty, tz;
        if (e.tgt != null) {
            tx = cx + e.tgt[0];
            ty = py + e.tgt[1];
            tz = cz + e.tgt[2];
        } else {
            int[] d = DIR[e.face];
            tx = cx - d[0];
            ty = cy - d[1];
            tz = cz - d[2];
        }
        c.p.inventory.items[0] = new ItemStack(e.item, 64, e.dmg);
        c.lines.add("held i:" + c.i + " i:" + e.item + " i:64 i:" + e.dmg);
        ScenarioBow.look(c, e.yaw, 0.0F);
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(tx, ty, tz, e.face, e.item, 64, e.dmg, 0.5F, e.hy, 0.5F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            plan();
        }
        if (c.i < 3) return;
        for (int w = 0; w < waves; w++) {
            if (c.i == waveTick(w)) stageWave(c, w);
        }
        for (int k = 0; k < es.size(); k++) {
            if (c.i == waveTick(wave[k]) + 1 + 2 * slot[k]) click(c, k);
        }
    }
}
