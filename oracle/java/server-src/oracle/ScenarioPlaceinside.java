package oracle;

import net.minecraft.entity.ItemEntity;
import net.minecraft.entity.projectile.ArrowEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "placeinside" (P6): a player places stone where it stands and where other things are. The player is no
 * obstacle to its own placement ({@code World.canPlace(..., entity = player, ...)} from {@code BlockItem.onPlace}: the
 * player is excluded by {@code isUnobstructed(box, ignore)}), a pig and an ender crystal are (refused), an item entity
 * and an arrow are not (they do not {@code blocksBuilding}), and empty air takes the stone.
 *
 * <p>Ticks: 2 the stage (a stone floor at y - 1 and a stone block at the head's side); 3 the item, the arrow, the pig and
 * the crystal; then one right-click a tick: empty air (6), an item's cell (8), a pig's cell (10), a crystal's cell (12),
 * an arrow's cell (14), the head cell from the side (16), the feet cell from the floor (18). Recorded as {@code put}, {@code
 * fill}, {@code oent} (item, arrow), {@code omob} (pig), {@code ocrystal}, all with the tick first where they have one.
 */
final class ScenarioPlaceinside extends Scenario {
    int px, py, pz;

    boolean secondPlayer() {
        return false;
    }

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    /** A right-click on a block face with the stone in the selected slot. */
    void click(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 0.5F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            c.p.inventory.items[0] = new ItemStack(1, 64, 0);
            fill(c, px - 5, py, pz - 5, px + 5, py + 3, pz + 5, 0);
            fill(c, px - 5, py - 1, pz - 5, px + 5, py - 1, pz + 5, 1);
            put(c, px - 1, py + 1, pz, 1, 0);
        }
        if (c.i == 3) {
            double x = px - 2.5, y = py + 0.1, z = pz + 0.5;
            ItemEntity item = new ItemEntity(c.world, x, y, z, new ItemStack(4, 3, 0));
            c.world.addEntity(item);
            c.lines.add("oent i:" + c.i + " i:1 d:" + D157.d(x) + " d:" + D157.d(y) + " d:" + D157.d(z) + " d:0 d:0 d:0 i:0");
            x = px + 3.5;
            y = py + 0.25;
            z = pz + 1.5;
            ArrowEntity arrow = new ArrowEntity(c.world, x, y, z);
            c.world.addEntity(arrow);
            c.lines.add("oent i:" + c.i + " i:10 d:" + D157.d(x) + " d:" + D157.d(y) + " d:" + D157.d(z) + " d:0 d:0 d:0 i:0");
            x = px + 1.5;
            y = py;
            z = pz + 0.5;
            net.minecraft.entity.living.mob.MobEntity pig = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(90, c.world);
            pig.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
            c.world.addEntity(pig);
            c.lines.add("omob i:" + c.i + " i:90 d:" + D157.d(x) + " d:" + D157.d(y) + " d:" + D157.d(z) + " f:" + Integer.toHexString(Float.floatToRawIntBits(90.0F)) + " i:0");
            x = px - 1.0;
            y = py;
            z = pz - 2.0;
            net.minecraft.entity.Entity crystal = net.minecraft.entity.Entities.create(200, c.world);
            crystal.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
            c.world.addEntity(crystal);
            c.lines.add("ocrystal i:" + c.i + " d:" + D157.d(x) + " d:" + D157.d(y) + " d:" + D157.d(z) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)));
        }
        if (c.i == 6) click(c, px + 3, py - 1, pz - 3, 1);
        if (c.i == 8) click(c, px - 3, py - 1, pz, 1);
        if (c.i == 10) click(c, px + 1, py - 1, pz, 1);
        if (c.i == 12) click(c, px - 1, py - 1, pz - 2, 1);
        if (c.i == 14) click(c, px + 3, py - 1, pz + 1, 1);
        if (c.i == 16) click(c, px - 1, py + 1, pz, 5);
        if (c.i == 18) click(c, px, py - 1, pz, 1);
    }
}
