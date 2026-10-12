package oracle;

import net.minecraft.item.ItemStack;

/**
 * A player right-clicks the air with each item whose use() does nothing (one per tick, from slot 0: the ids whose
 * startUsing is the base one, the arrow, the painting, the records, ...), then blocks with a diamond sword for 50
 * ticks (past the 32 of the milk: the block lasts 72000) and releases it, drinks a milk bucket to the end (32 ticks: the
 * drinking sounds, the empty bucket back), blocks with an iron sword that a slot change drops (the release then finds
 * nothing), and blocks with a gold sword (283) for 30 ticks before the release.
 */
final class ScenarioUseair extends Scenario {
    /** Every item id whose use() does nothing (no startUsing override in its class chain). */
    static final int[] NOOP = {256, 257, 258, 259, 262, 263, 264, 265, 266, 269, 270, 271, 273, 274, 275, 277, 278, 279, 280, 281, 284, 285, 286, 287, 288, 289, 290, 291, 292, 293, 294, 295, 296, 318, 321, 323, 324, 328, 329, 330, 331, 334, 336, 337, 338, 339, 340, 341, 342, 343, 345, 347, 348, 351, 352, 353, 354, 355, 356, 359, 361, 362, 369, 370, 371, 372, 376, 377, 378, 379, 380, 382, 385, 388, 389, 390, 397, 399, 401, 402, 403, 404, 405, 406, 407, 408, 417, 418, 419, 420, 421, 2256, 2257, 2258, 2259, 2260, 2261, 2262, 2263, 2264, 2265, 2266, 2267};

    /** The client right-clicking the air with the item in the selected slot (face 255). */
    static void useAir(Ctx c, int id) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, id, 1, 0, 0.0F, 0.0F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        int n = NOOP.length;
        // one no-op item per tick, from slot 0
        if (i >= 2 && i < 2 + n) {
            int id = NOOP[i - 2];
            c.p.inventory.items[0] = new ItemStack(id, 1, 0);
            useAir(c, id);
        }
        // a diamond sword blocks for 50 ticks, then is released
        int s = 2 + n;
        if (i == s) {
            c.p.inventory.items[0] = new ItemStack(276, 1, 0);
            useAir(c, 276);
        }
        if (i == s + 50) release(c);
        // a milk bucket drunk to the end (32 ticks; the bucket comes back empty)
        int m = s + 52;
        if (i == m) {
            c.p.inventory.items[0] = new ItemStack(335, 1, 0);
            useAir(c, 335);
        }
        // an iron sword blocks, a slot change drops the block, and the release finds nothing
        int t = m + 42;
        if (i == t) {
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            useAir(c, 267);
        }
        if (i == t + 5) selectSlot(c, 1);
        if (i == t + 6) selectSlot(c, 0);
        if (i == t + 8) release(c);
        // a gold sword blocks for 30 ticks, then is released
        int g = t + 10;
        if (i == g) {
            c.p.inventory.items[0] = new ItemStack(283, 1, 0);
            useAir(c, 283);
        }
        if (i == g + 30) release(c);
    }

    static void release(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(5, 0, 0, 0, 0));
    }
}
