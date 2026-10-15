package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "portalobs" (D233, play-test 2 item 2): nether portals lit next to unrelated obsidian. Four 2 x 3 frames along x
 * (no corner blocks) six apart on a stone floor five blocks ahead. Flint and steel on the bottom of: frame 0 under the left
 * cell with an extra obsidian beside the fire cell on the z axis (PortalBlock.create finds obsidian on both axes and
 * returns false: plain fire, vanilla), frame 1 under the right cell with obsidian diagonally above (a portal), frame 2 under
 * the left cell with obsidian outside the frame's side (a portal), frame 3 with obsidian on the other z side (no portal).
 * Then frame 0's extra obsidian is removed and the fire relit (a portal). Every block set is recorded as {@code setb
 * i:tick x y z id meta flags}, the held stack as {@code held i:tick id count damage}. {@code Item.random} is pinned.
 */
final class ScenarioPortalobs extends Scenario {
    int px, py, pz, cx, cz;

    void setb(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("setb i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) setb(c, x, y, z, id, 0, 2);
    }

    void frameX(Ctx c, int x, int z) {
        fill(c, x, py - 1, z, x + 1, py - 1, z, 49);
        fill(c, x - 1, py, z, x - 1, py + 2, z, 49);
        fill(c, x + 2, py, z, x + 2, py + 2, z, 49);
        fill(c, x, py + 3, z, x + 1, py + 3, z, 49);
    }

    void light(Ctx c, int x, int y, int z) throws Exception {
        c.p.inventory.items[0] = new ItemStack(259, 1, 0);
        c.lines.add("held i:" + c.i + " i:259 i:1 i:0");
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, 1, 259, 1, 0, 0.5F, 1.0F, 0.5F));
    }

    int fx(int k) {
        return cx - 9 + 6 * k;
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
            fill(c, cx - 12, py - 3, cz - 4, cx + 12, py + 8, cz + 4, 0);
            fill(c, cx - 12, py - 3, cz - 4, cx + 12, py - 1, cz + 4, 1);
            for (int k = 0; k < 4; k++) frameX(c, fx(k), cz);
            setb(c, fx(0), py, cz + 1, 49, 0, 2);
            setb(c, fx(1) + 1, py + 1, cz - 1, 49, 0, 2);
            setb(c, fx(2) + 3, py, cz, 49, 0, 2);
            setb(c, fx(3), py, cz - 1, 49, 0, 2);
        }
        if (i == 6) light(c, fx(0), py - 1, cz);
        if (i == 10) light(c, fx(1) + 1, py - 1, cz);
        if (i == 14) light(c, fx(2), py - 1, cz);
        if (i == 18) light(c, fx(3), py - 1, cz);
        if (i == 40) setb(c, fx(0), py, cz + 1, 0, 0, 3);
        if (i == 44) setb(c, fx(0), py, cz, 0, 0, 3);
        if (i == 48) light(c, fx(0), py - 1, cz);
    }
}
