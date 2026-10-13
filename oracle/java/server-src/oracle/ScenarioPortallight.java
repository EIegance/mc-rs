package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "portallight" (D156, step 1 of the Nether): lighting and breaking nether portals, no travel. On a stone floor
 * five blocks ahead three obsidian frames (2 x 3 openings, no corner blocks): A along x, B along z, C along x with its top
 * missing. Flint and steel is used on the bottom of A (a portal appears), of B (the fire sits at the right-hand cell: the
 * frame is found from there) and of C (no portal: plain fire). Then the probe breaks A's top (the portal blocks collapse),
 * puts it back and relights, breaks B's bottom, completes C and lights it, and breaks A's side. Every block set is
 * recorded as {@code setb i:tick x y z id meta flags}, the held stack as {@code held i:tick id count damage}.
 * {@code Item.random} (the flint's sound pitch) is pinned.
 */
final class ScenarioPortallight extends Scenario {
    int px, py, pz, cx, cz;

    void setb(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("setb i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) setb(c, x, y, z, id, 0, 2);
    }

    /** A frame along x whose interior's left cell is (x, py, z): the bottom row, the two sides and the top. */
    void frameX(Ctx c, int x, int z, boolean top) {
        fill(c, x, py - 1, z, x + 1, py - 1, z, 49);
        fill(c, x - 1, py, z, x - 1, py + 2, z, 49);
        fill(c, x + 2, py, z, x + 2, py + 2, z, 49);
        if (top) fill(c, x, py + 3, z, x + 1, py + 3, z, 49);
    }

    /** A frame along z whose interior's first cell is (x, py, z). */
    void frameZ(Ctx c, int x, int z) {
        fill(c, x, py - 1, z, x, py - 1, z + 1, 49);
        fill(c, x, py, z - 1, x, py + 2, z - 1, 49);
        fill(c, x, py, z + 2, x, py + 2, z + 2, 49);
        fill(c, x, py + 3, z, x, py + 3, z + 1, 49);
    }

    void light(Ctx c, int x, int y, int z) throws Exception {
        c.p.inventory.items[0] = new ItemStack(259, 1, 0);
        c.lines.add("held i:" + c.i + " i:259 i:1 i:0");
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, 1, 259, 1, 0, 0.5F, 1.0F, 0.5F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            try {
                java.lang.reflect.Field f = Names.field(net.minecraft.item.Item.class, "random");
                f.setAccessible(true);
                f.set(null, new java.util.Random(145));
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("itemrandom l:145");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            cx = px;
            cz = pz + 5;
            fill(c, cx - 8, py - 3, cz - 4, cx + 8, py + 8, cz + 4, 0);
            fill(c, cx - 8, py - 3, cz - 4, cx + 8, py - 1, cz + 4, 1);
            frameX(c, cx, cz, true);
            frameZ(c, cx + 5, cz);
            frameX(c, cx - 4, cz, false);
        }
        if (i == 6) light(c, cx, py - 1, cz);
        if (i == 10) light(c, cx + 5, py - 1, cz + 1);
        if (i == 14) light(c, cx - 4, py - 1, cz);
        if (i == 30) setb(c, cx, py + 3, cz, 0, 0, 3);
        if (i == 44) setb(c, cx, py + 3, cz, 49, 0, 2);
        if (i == 48) light(c, cx, py - 1, cz);
        if (i == 60) setb(c, cx + 5, py - 1, cz, 0, 0, 3);
        if (i == 70) fill(c, cx - 4, py + 3, cz, cx - 3, py + 3, cz, 49);
        if (i == 74) light(c, cx - 3, py - 1, cz);
        if (i == 90) setb(c, cx - 1, py + 1, cz, 0, 0, 3);
    }
}
