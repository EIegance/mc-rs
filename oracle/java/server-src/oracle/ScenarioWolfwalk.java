package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "wolfwalk": a wolf is tamed with bones (whatever the clicks leave: it is made to stand up if it sits), then
 * the player walks east at 0.2 blocks per tick for 100 ticks and back: the tame wolf follows its owner (path, and the
 * teleport when it is far and finds no path), a wild wolf and a sheep stay. A second player joins at 40.
 */
final class ScenarioWolfwalk extends Scenario {
    int[] ids;
    double x0, y0, z0;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta);
    }

    void before(Ctx c) throws Exception {
        if (c.i < 60 || c.i > 400) {
            standStill(c);
        }
        if (c.i == 1) {
            x0 = c.p.x;
            y0 = c.p.y;
            z0 = c.p.z;
        }
        if (c.i == 3) {
            // a flat stone lane to the east, air above it
            int px = net.minecraft.util.math.MathHelper.floor(c.p.x), py = net.minecraft.util.math.MathHelper.floor(c.p.y), pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            fill(c, px, py, pz - 3, px + 40, py + 6, pz + 3, 0, 0);
            fill(c, px, py - 1, pz - 3, px + 40, py - 1, pz + 3, 1, 0);
        }
        if (c.i == 2) {
            ids = placeMobs(c, 95, 95, 91);
            c.p.inventory.items[0] = new ItemStack(352, 32, 0);
        }
        if (c.i >= 6 && c.i <= 30 && (c.i - 6) % 4 == 0) interact(c, ids[0], 0);
        if (c.i == 40) selectSlot(c, 4);
        if (c.i == 50 && ((net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity) entity(c, ids[0])).isSitting()) interact(c, ids[0], 0);
        if (c.i >= 60 && c.i <= 400) {
            int k = c.i - 60;
            double dx = k <= 100 ? 0.2 * k : k <= 200 ? 0.2 * (200 - k) : 0.0;
            double x = x0 + dx;
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(x, y0, y0 + 1.62, z0, c.p.yaw, c.p.pitch, true));
        }
    }
}
