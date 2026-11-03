package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "carts3" (D160): a minecart put on the rail under the player's feet (it overlaps him: both push each other every
 * tick), a pig let loose beside it (pushed by the cart's neighbours), a second cart on a raised line that ends in the air: a
 * sprinting hit with a sword (knockback) sends it along the rail and off the end, where it falls and rolls on the floor; then
 * a cart-breaking hit with the sword (the cart item drops). Recorded as {@code fill}, {@code put}, {@code give}, {@code mob}.
 * A second player watches from 40.
 */
final class ScenarioCarts3 extends Scenario {
    int px, py, pz;
    int cart1 = -1, cart2 = -1;

    void put(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("put i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void give(Ctx c, int slot, int id, int count) {
        c.p.inventory.items[slot] = new ItemStack(id, count, 0);
        c.lines.add("give i:" + slot + " i:" + id + " i:" + count);
    }

    void click(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.5F));
    }

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void action(Ctx c, int action) throws Exception {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = action;
        pk.data = 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    int find(Ctx c, int not) {
        int id = -1;
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.vehicle.MinecartEntity && ((net.minecraft.entity.Entity) o).networkId != not) id = ((net.minecraft.entity.Entity) o).networkId;
        }
        return id;
    }

    void before(Ctx c) throws Exception {
        // ChunkIo.waitUntilFinished() opens the probe's IO gate (PlayerProbe.drainIo) and leaves it open for the tick: the File IO
        // Thread then writes the queued saves while the server thread works, and the identity-hash order of the ticking set depends
        // on the machine's load (see ScenarioBoatride.before). The gate is closed again after the tick's setup, as ScenarioDims.before does.
        String gate = System.getProperty("oracle.iogate");
        beforeInner(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
    }

    void beforeInner(Ctx c) throws Exception {
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 10, py, pz - 6, px + 10, py + 5, pz + 8, 0);
            fill(c, px - 10, py - 1, pz - 6, px + 10, py - 1, pz + 8, 1);
            // the rail under the player; the raised line (stone one up, rails on top) from x - 6 to x + 2
            put(c, px, py, pz, 66, 0, 3);
            for (int x = px - 6; x <= px + 2; x++) {
                put(c, x, py, pz + 4, 1, 0, 3);
                put(c, x, py + 1, pz + 4, 66, 0, 3);
            }
            give(c, 0, 328, 2);
            give(c, 1, 276, 1);
            // a pig 2 blocks away, let loose
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(90, c.world);
            m.setPositionAndAngles(px + 3.5, py, pz - 1.5, 0.0F, 0.0F);
            c.world.addEntity(m);
            c.lines.add("mob i:90 d:" + Long.toHexString(Double.doubleToRawLongBits(px + 3.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) py))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(pz - 1.5)) + " f:0");
        }
        if (i == 3) PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(c.p.x + 0.2, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        if (i == 4) click(c, px, py, pz, 1);
        if (i == 6) cart1 = find(c, -1);
        if (i == 40) click(c, px - 4, py + 1, pz + 4, 1);
        if (i == 42) cart2 = find(c, cart1);
        if (i == 46) look(c, 270.0F, 0.0F);
        if (i == 48) action(c, 4);
        if (i == 49) selectSlot(c, 8);
        if (i == 50) interact(c, cart2, 1);
        if (i == 100) selectSlot(c, 1);
        if (i == 120) interact(c, cart1, 1);
    }
}
