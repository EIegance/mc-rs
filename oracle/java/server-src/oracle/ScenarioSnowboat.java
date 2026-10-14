package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "snowboat" (D181): snowballs thrown at a boat. At 2 a stone floor (8 x 7) with clear air above it is set
 * ({@code wfill}), a boat is placed on it two and a half blocks east of the player ({@code boatat}), and four snowballs
 * are put in hotbar slot 0 ({@code give}). The player looks east and down at the boat (yaw 270, pitch 33) and throws
 * one snowball at 5 and another at 25 (use air). A snowball that meets the boat calls
 * {@code takeDamage(thrown, 0)}: the boat swings and its damage timer is set, with no damage and no break. The static
 * {@code Item.random} (the throw sound's pitch) is pinned to seed 171 at tick 1 ({@code itemrandom}). 40 ticks, no
 * natural spawning.
 */
final class ScenarioSnowboat extends Scenario {
    int px, py, pz;

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void give(Ctx c, int slot, int id, int count) {
        c.p.inventory.items[slot] = new ItemStack(id, count, 0);
        c.lines.add("give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count);
    }

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void useAir(Ctx c, int id) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, id, 1, 0, 0.0F, 0.0F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        // the throw sound's pitch comes from the static Item.random, unseeded in vanilla (a clock seed): pinned (D64)
        if (c.i == 1) PotionUtil.pinItemRandom(c, 171);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px + 1, py - 1, pz - 3, px + 8, py - 1, pz + 3, 1);
            fill(c, px + 1, py, pz - 3, px + 8, py + 3, pz + 3, 0);
            double bx = px + 2.5, by = py, bz = pz + 0.5;
            c.world.addEntity(new net.minecraft.entity.vehicle.BoatEntity(c.world, bx, by, bz));
            c.lines.add("boatat i:" + c.i + " d:" + hex(bx) + " d:" + hex(by) + " d:" + hex(bz));
            give(c, 0, 332, 4);
        }
        if (c.i == 3) look(c, 270.0F, 33.0F);
        if (c.i == 4) selectSlot(c, 0);
        if (c.i == 5) useAir(c, 332);
        if (c.i == 25) useAir(c, 332);
    }
}
