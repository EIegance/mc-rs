package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.decoration.DecorationEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "hanging2" (D164): what else breaks paintings and item frames. Arrows shot at a painting and at a frame with a
 * stick in it (the shooter is a survival player: the items drop); a TNT block next to a painting and a frame blown up
 * (lit with flint and steel: the igniter is the player); a piston that extends through a painting's cell (the painting
 * is moved: it breaks). A second player (joined at 40) watches. Gives are recorded as {@code give}, blocks as
 * {@code wfill}; {@code Item.random} (the bow's sound pitch) is pinned.
 */
final class ScenarioHanging2 extends Scenario {
    int px, py, pz;

    void useOn(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack s = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, s == null ? -1 : s.id, s == null ? 0 : s.size, s == null ? 0 : s.getMetadata(), 0.5F, 1.0F, 0.5F));
    }

    DecorationEntity find(Ctx c, int x, int y, int z) {
        for (Object o : c.world.entities) {
            if (o instanceof DecorationEntity) {
                DecorationEntity d = (DecorationEntity) o;
                if (d.blockX == x && d.blockY == y && d.blockZ == z && !d.removed) return d;
            }
        }
        throw new IllegalStateException("no hanging entity at " + x + " " + y + " " + z);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            try {
                java.lang.reflect.Field f = Names.field(net.minecraft.item.Item.class, "random");
                f.setAccessible(true);
                f.set(null, new java.util.Random(95));
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("itemrandom l:95");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 5, py, pz - 2, px + 9, py + 6, pz + 9, 0, 0);
            PotionUtil.fill(c, px - 5, py - 1, pz - 2, px + 9, py - 1, pz + 9, 1, 0);
            // the wall the arrows fly at (z + 6), the wall of the TNT test (x + 6, z + 1 .. z + 5), the piston's wall block
            PotionUtil.fill(c, px - 3, py, pz + 6, px + 3, py + 4, pz + 6, 1, 0);
            PotionUtil.fill(c, px + 6, py, pz + 1, px + 6, py + 4, pz + 5, 1, 0);
            PotionUtil.fill(c, px - 3, py, pz + 5, px - 3, py + 1, pz + 5, 1, 0);
            PotionUtil.give(c, 0, 261, 1, 0);
            PotionUtil.give(c, 1, 262, 16, 0);
            PotionUtil.give(c, 2, 321, 4, 0);
            PotionUtil.give(c, 3, 389, 4, 0);
            PotionUtil.give(c, 4, 259, 1, 0);
            PotionUtil.give(c, 5, 280, 8, 0);
            PotionUtil.give(c, 6, 332, 8, 0);
        }
        if (i == 5) selectSlot(c, 2);
        if (i == 6) useOn(c, px, py + 2, pz + 6, 2);
        if (i == 8) useOn(c, px + 6, py + 1, pz + 3, 4);
        if (i == 10) useOn(c, px - 3, py, pz + 5, 2);
        if (i == 11) useOn(c, px - 2, py + 2, pz + 6, 2);
        if (i == 13) selectSlot(c, 3);
        if (i == 14) useOn(c, px + 2, py + 1, pz + 6, 2);
        if (i == 16) useOn(c, px + 6, py + 2, pz + 1, 4);
        if (i == 20) selectSlot(c, 5);
        if (i == 22) interact(c, find(c, px + 2, py + 1, pz + 6).networkId, 0);
        if (i == 24) interact(c, find(c, px + 6, py + 2, pz + 1).networkId, 0);
        // the bow: the painting, then the frame
        if (i == 28) selectSlot(c, 0);
        if (i == 30) ScenarioBow.aim(c, find(c, px, py + 2, pz + 6));
        if (i == 32) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 261, 1, 0, 0.0F, 0.0F, 0.0F));
        if (i == 54) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(5, 0, 0, 0, 0));
        if (i == 70) ScenarioBow.aim(c, find(c, px + 2, py + 1, pz + 6));
        if (i == 72) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 261, 1, 0, 0.0F, 0.0F, 0.0F));
        if (i == 94) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(5, 0, 0, 0, 0));
        // a snowball at another painting
        if (i == 110) selectSlot(c, 6);
        if (i == 112) ScenarioBow.aim(c, find(c, px - 2, py + 2, pz + 6));
        if (i == 114) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 332, 8, 0, 0.0F, 0.0F, 0.0F));
        // the TNT, lit with flint and steel
        if (i == 118) ScenarioBow.look(c, 0.0F, 0.0F);
        if (i == 120) PotionUtil.fill(c, px + 4, py, pz + 3, px + 4, py, pz + 3, 46, 0);
        if (i == 122) selectSlot(c, 4);
        if (i == 124) useOn(c, px + 4, py, pz + 3, 1);
        // the piston with a redstone block beside it
        if (i == 230) PotionUtil.fill(c, px - 3, py, pz + 3, px - 3, py, pz + 3, 33, 3);
        if (i == 236) {
            c.world.setBlockWithMetadata(px - 4, py, pz + 3, 152, 0, 3);
            c.lines.add("wfill i:" + i + " i:" + (px - 4) + " i:" + py + " i:" + (pz + 3) + " i:" + (px - 4) + " i:" + py + " i:" + (pz + 3) + " i:152 i:0 i:3");
        }
    }
}
