package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "tooluse" (D145): flint and steel, hoes and TNT lit by hand. A series of tests, each in the same 9 x 9 area five
 * blocks in front of the player (stone floor at py - 3 .. py - 1, air up to py + 12, rebuilt at the test's first tick; every
 * block set is recorded as {@code fill} / {@code put}, flags 2, and replayed by the Rust test) with a few clicks on blocks
 * in it. The subclass {@link ScenarioBonemeal} (variant "bonemeal") reuses the machinery with other tests.
 * {@code Item.random} (the flint's sound pitch, the grass bone meal scatters) is pinned to a seed.
 */
class ScenarioTooluse extends Scenario {
    /** One right-click on the block at (dx, dy, dz) from the area's centre (at the player's feet height). */
    static final class Click {
        int item, dmg, count, face, dx, dy, dz;
        Click(int item, int dmg, int count, int face, int dx, int dy, int dz) {
            this.item = item;
            this.dmg = dmg;
            this.count = count;
            this.face = face;
            this.dx = dx;
            this.dy = dy;
            this.dz = dz;
        }
    }

    static final class T {
        int[] puts = new int[0];
        List<Click> clicks = new ArrayList<Click>();
        int tail = 8;
        T puts(int... p) { puts = p; return this; }
        T tail(int t) { tail = t; return this; }
        T click(int item, int dmg, int face, int dx, int dy, int dz) {
            clicks.add(new Click(item, dmg, 1, face, dx, dy, dz));
            return this;
        }
        T clicks(int n, int item, int dmg, int count, int face, int dx, int dy, int dz) {
            for (int k = 0; k < n; k++) clicks.add(new Click(item, dmg, count, face, dx, dy, dz));
            return this;
        }
    }

    static T t() { return new T(); }

    List<T> tests() {
        List<T> l = new ArrayList<T>();
        // ---- flint and steel: the floor, a pillar's side, under a ceiling, a filled cell, one use left, broken, on planks
        l.add(t().click(259, 0, 1, 0, -1, 0));
        l.add(t().puts(1, 0, 0, 1, 0).click(259, 0, 4, 1, 0, 0));
        l.add(t().puts(0, 2, 0, 1, 0).click(259, 0, 0, 0, 2, 0));
        l.add(t().puts(0, 0, 0, 5, 0).click(259, 0, 1, 0, -1, 0));
        l.add(t().click(259, 63, 1, 0, -1, 0));
        l.add(t().click(259, 64, 1, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 5, 0).click(259, 0, 1, 0, -1, 0).tail(20));
        l.add(t().puts(0, 0, 0, 46, 0).click(290, 0, 1, 0, 0, 0).click(4, 0, 1, 0, 0, 0));
        // ---- hoes: every tier on grass and dirt, from below (refused), a covered block, stone, the side, a worn hoe
        l.add(t().puts(0, -1, 0, 2, 0).click(290, 0, 1, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 3, 0).click(291, 0, 1, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 2, 0).click(292, 0, 1, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 3, 0).click(293, 0, 1, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 2, 0).click(294, 0, 1, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 2, 0).click(293, 5, 0, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 2, 0, 0, 0, 0, 1, 0).click(293, 0, 1, 0, -1, 0));
        l.add(t().click(293, 0, 1, 0, -1, 0).click(292, 3, 1, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 2, 0, 1, 0, 0, 1, 0).click(291, 0, 4, 0, -1, 0).click(291, 7, 5, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 2, 0).click(290, 59, 1, 0, -1, 0));
        l.add(t().puts(0, -1, 0, 110, 0, 1, -1, 0, 60, 0, 2, -1, 0, 3, 0, -1, -1, 0, 2, 0, -1, 0, 0, 31, 1)
                .click(292, 0, 1, 0, -1, 0).click(292, 0, 1, 1, -1, 0).click(292, 0, 1, 2, -1, 0).click(292, 0, 1, -1, -1, 0));
        // ---- a primed TNT block lit by hand: the last test (it goes off 80 ticks later)
        l.add(t().puts(0, 0, 0, 46, 0).click(259, 0, 1, 0, 0, 0).tail(120));
        return l;
    }

    List<T> ts;
    int px, py, pz, cx, cz;
    int[] start;
    boolean seeded;

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    /** The floor block of the area (grass floor for the bone meal test). */
    int floorTop() {
        return 1;
    }

    void stage(Ctx c, T t) {
        fill(c, cx - 4, py - 3, cz - 4, cx + 4, py + 12, cz + 4, 0);
        fill(c, cx - 4, py - 3, cz - 4, cx + 4, py - 1, cz + 4, 1);
        for (int j = 0; j + 4 < t.puts.length; j += 5) put(c, cx + t.puts[j], py + t.puts[j + 1], cz + t.puts[j + 2], t.puts[j + 3], t.puts[j + 4]);
    }

    void click(Ctx c, Click k) throws Exception {
        c.p.inventory.items[0] = new ItemStack(k.item, k.count, k.dmg);
        c.lines.add("held i:" + c.i + " i:" + k.item + " i:" + k.count + " i:" + k.dmg);
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(cx + k.dx, py + k.dy, cz + k.dz, k.face, k.item, k.count, k.dmg, 0.5F, 0.5F, 0.5F));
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
            ts = tests();
            start = new int[ts.size()];
            int s = 6;
            for (int k = 0; k < ts.size(); k++) {
                start[k] = s;
                s += 3 + 3 * ts.get(k).clicks.size() + ts.get(k).tail;
            }
            c.lines.add("tools i:" + ts.size() + " i:" + s);
        }
        if (i < 3) return;
        for (int k = 0; k < ts.size(); k++) {
            T t = ts.get(k);
            if (i == start[k]) stage(c, t);
            for (int j = 0; j < t.clicks.size(); j++) {
                if (i == start[k] + 2 + 3 * j) click(c, t.clicks.get(j));
            }
        }
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
