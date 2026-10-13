package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "buckets" (D145): the player right-clicks the air with a bucket. A series of tests, one every 14 ticks, each in
 * the same 5 x 5 pit four blocks in front of the player (stone floor, a two-high wall around it, rebuilt at the test's
 * first tick; every block set is recorded as {@code fill} / {@code put}, flags 2, and replayed by the Rust test): fill
 * from water and lava sources (an empty bucket, a stack of two, with a full inventory), empty a water / lava bucket on
 * the floor, against the wall, onto tall grass and a torch and into water, flowing water that cannot be taken, the
 * floor, the sky; a cow milked with one bucket and with two. The client turns to the aimed block one tick before the use.
 */
final class ScenarioBuckets extends Scenario {
    static final class B {
        int item, count = 1, dmg;
        int[] puts = new int[0];
        int[] aim;
        float pitch = Float.NaN;
        boolean fullInv;
        B(int item) { this.item = item; }
        B count(int n) { count = n; return this; }
        B puts(int... p) { puts = p; return this; }
        B aim(int dx, int dy, int dz) { aim = new int[]{dx, dy, dz}; return this; }
        B pitch(float p) { pitch = p; return this; }
        B fullInv() { fullInv = true; return this; }
    }

    static B b(int item) { return new B(item); }

    static List<B> tests() {
        List<B> l = new ArrayList<B>();
        // a source in a one-block pit: stone around it at the floor
        int[] pitW = {0, 0, 0, 9, 0};
        int[] pitL = {0, 0, 0, 11, 0};
        // fill: still water / still lava / the flowing blocks' source form / flowing (not a source) / falling water
        l.add(b(325).puts(pitW).aim(0, 0, 0));
        l.add(b(325).count(2).puts(pitL).aim(0, 0, 0));
        l.add(b(325).puts(0, 0, 0, 8, 0).aim(0, 0, 0));
        l.add(b(325).puts(0, 0, 0, 10, 0).aim(0, 0, 0));
        l.add(b(325).puts(0, 0, 0, 8, 3).aim(0, 0, 0));
        l.add(b(325).puts(0, 0, 0, 8, 8).aim(0, 0, 0));
        l.add(b(325).count(2).puts(pitW).aim(0, 0, 0).fullInv());
        l.add(b(325).aim(0, -1, 0));
        // empty: onto the floor, against the wall, onto tall grass and a torch (broken first), into water (lava over it)
        l.add(b(326).aim(0, -1, 0));
        l.add(b(327).aim(0, -1, 0));
        l.add(b(327).aim(0, 0, -2));
        l.add(b(326).aim(1, 0, -2).puts(1, 0, -1, 31, 1));
        l.add(b(326).puts(1, 0, 0, 31, 1).aim(1, -1, 0));
        l.add(b(326).puts(0, 0, 0, 50, 5).aim(0, -1, 0));
        l.add(b(327).puts(0, 0, 0, 9, 0).aim(0, -1, 0));
        l.add(b(326).puts(0, 0, 0, 10, 0).aim(0, -1, 0));
        l.add(b(326).pitch(-60.0F));
        l.add(b(327).aim(2, 0, 0));
        return l;
    }

    List<B> ts;
    int px, py, pz, cx, cz;
    int[] cowIds;

    static int startOf(int k) {
        return 14 + 14 * k;
    }

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void stage(Ctx c, B t) {
        fill(c, cx - 2, py - 3, cz - 2, cx + 2, py + 4, cz + 2, 0);
        fill(c, cx - 2, py - 3, cz - 2, cx + 2, py - 1, cz + 2, 1);
        fill(c, cx - 2, py, cz - 2, cx + 2, py + 1, cz - 2, 1);
        fill(c, cx - 2, py, cz + 2, cx + 2, py + 1, cz + 2, 1);
        fill(c, cx - 2, py, cz - 2, cx - 2, py + 1, cz + 2, 1);
        fill(c, cx + 2, py, cz - 2, cx + 2, py + 1, cz + 2, 1);
        for (int j = 0; j + 4 < t.puts.length; j += 5) put(c, cx + t.puts[j], py + t.puts[j + 1], cz + t.puts[j + 2], t.puts[j + 3], t.puts[j + 4]);
    }

    /** The client turning to look at a point (yaw / pitch from the eyes). */
    static void aimAt(Ctx c, double x, double y, double z) throws Exception {
        double dx = x - c.p.x, dz = z - c.p.z;
        double dy = y - (c.p.y + 1.62);
        float yaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        float pitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
        ScenarioBow.look(c, yaw, pitch);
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
            cz = pz + 4;
            ts = tests();
            cowIds = placeMobs(c, 92);
        }
        if (i < 3) return;
        // milk a cow: a bucket, then a stack of two
        if (i == 4) hold(c, 325, 1);
        if (i == 5 && cowIds.length > 0) interact(c, cowIds[0], 0);
        if (i == 8) hold(c, 325, 2);
        if (i == 9 && cowIds.length > 0) interact(c, cowIds[0], 0);
        for (int k = 0; k < ts.size(); k++) {
            B t = ts.get(k);
            int s = startOf(k);
            if (i == s) stage(c, t);
            if (i == s + 1) {
                if (t.aim != null) aimAt(c, cx + t.aim[0] + 0.5, py + t.aim[1] + 0.5, cz + t.aim[2] + 0.5);
                else ScenarioBow.look(c, 0.0F, t.pitch);
            }
            if (i == s + 2) {
                hold(c, t.item, t.count);
                if (t.fullInv) {
                    for (int j = 1; j < 36; j++) c.p.inventory.items[j] = new ItemStack(4, 64, 0);
                    c.lines.add("fillinv i:" + i);
                }
                PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, t.item, t.count, 0, 0.0F, 0.0F, 0.0F));
            }
        }
    }

    static void hold(Ctx c, int item, int count) {
        c.p.inventory.items[0] = new ItemStack(item, count, 0);
        c.lines.add("held i:" + c.i + " i:" + item + " i:" + count + " i:0");
    }
}
