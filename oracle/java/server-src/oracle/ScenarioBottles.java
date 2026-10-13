package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "bottles" (D166, mutation gap of D162's brewing.rs: a glass bottle used on water takes one from its stack):
 * the player right-clicks water with a stack of two glass bottles (one is left, a water bottle goes to the inventory),
 * then with a single bottle (the stack is gone, the water bottle replaces it in the hand's slot). The water is a source
 * in a 3 x 3 pit four blocks in front of the player (stone floor, cleared above; set with flags 2 and recorded as
 * {@code fill}, replayed by the Rust test). The client turns to the water one tick before each use. 30 ticks.
 */
final class ScenarioBottles extends Scenario {
    int px, py, pz, cx, cz;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    static void hold(Ctx c, int item, int count) {
        c.p.inventory.items[0] = new ItemStack(item, count, 0);
        c.lines.add("held i:" + c.i + " i:" + item + " i:" + count + " i:0");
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
            fill(c, cx - 1, py - 1, cz - 1, cx + 1, py - 1, cz + 1, 1);
            fill(c, cx - 1, py, cz - 1, cx + 1, py + 1, cz + 1, 0);
            fill(c, cx, py, cz, cx, py, cz, 9);
        }
        if (i == 4) ScenarioBuckets.aimAt(c, cx + 0.5, py + 0.5, cz + 0.5);
        if (i == 5) {
            hold(c, 374, 2);
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 374, 2, 0, 0.0F, 0.0F, 0.0F));
        }
        if (i == 12) ScenarioBuckets.aimAt(c, cx + 0.5, py + 0.5, cz + 0.5);
        if (i == 13) {
            hold(c, 374, 1);
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 374, 1, 0, 0.0F, 0.0F, 0.0F));
        }
    }
}
