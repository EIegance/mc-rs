package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "carts2" (D160): minecarts alone on a straight track along x (z + 2, from x - 8 to x + 7, flat, stone floor): a
 * powered rail run at the west end (a redstone block beside the first, a stone wall at the end: a cart standing there
 * is pushed away from the wall, then speeds up 0.06 a tick) throws a cart into one standing on plain rail; a detector
 * rail with a redstone lamp beside it and an activator rail with its own redstone block lie further east; the rails end
 * at x + 7 and the carts run off onto the floor. A chest minecart on a second short line (z + 3) is hit while the player
 * sprints (knocked along its rail), then punched until it breaks (its contents scatter, a chest and a minecart drop).
 * Recorded as {@code put}, {@code fill}, {@code give i:slot i:id i:count} and {@code cartitem i:slot i:id i:count}
 * (the chest cart's contents, set at 12). A second player watches from 40.
 */
final class ScenarioCarts2 extends Scenario {
    int px, py, pz;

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

    void action(Ctx c, int action) throws Exception {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = action;
        pk.data = 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    int chestCart = -1;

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
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 10, py, pz + 1, px + 10, py + 4, pz + 8, 0);
            fill(c, px - 10, py - 1, pz + 1, px + 10, py - 1, pz + 8, 1);
            // the main track: the stone wall at the west end, five powered rails, plain rails, a detector, plain, an activator
            put(c, px - 8, py, pz + 2, 1, 0, 3);
            put(c, px + 7, py, pz + 2, 66, 0, 3);
            for (int x = px - 7; x <= px + 6; x++) {
                int id = 66;
                if (x <= px - 3) id = 27;
                if (x == px + 3) id = 28;
                if (x == px + 5) id = 157;
                put(c, x, py, pz + 2, id, 0, 3);
            }
            // the redstone blocks under the first powered rail and the activator rail; the lamp beside the detector rail
            put(c, px - 7, py - 1, pz + 2, 152, 0, 3);
            put(c, px + 5, py - 1, pz + 2, 152, 0, 3);
            put(c, px + 3, py, pz + 1, 123, 0, 3);
            // the short line for the chest cart
            for (int x = px - 3; x <= px + 1; x++) put(c, x, py, pz + 3, 66, 0, 3);
            give(c, 0, 328, 1);
            give(c, 1, 328, 1);
            give(c, 2, 342, 1);
        }
        // cart B stands on plain rail; cart A on the first powered rail (against the wall)
        if (c.i == 4) selectSlot(c, 1);
        if (c.i == 5) click(c, px + 1, py, pz + 2, 1);
        if (c.i == 6) selectSlot(c, 2);
        if (c.i == 7) click(c, px, py, pz + 3, 1);
        if (c.i == 8) selectSlot(c, 0);
        if (c.i == 12) {
            // the chest cart's contents (the client would put them in through the menu)
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.vehicle.ChestMinecartEntity) {
                    net.minecraft.entity.vehicle.ChestMinecartEntity cc = (net.minecraft.entity.vehicle.ChestMinecartEntity) o;
                    chestCart = cc.networkId;
                    cc.setItem(0, new ItemStack(4, 64, 0));
                    cc.setItem(5, new ItemStack(1, 7, 0));
                    c.lines.add("cartitem i:0 i:4 i:64");
                    c.lines.add("cartitem i:5 i:1 i:7");
                }
            }
        }
        if (c.i == 14) click(c, px - 7, py, pz + 2, 1);
        // the player sprints and hits the chest cart (knockback along its rail), then punches until it breaks
        if (c.i == 100) action(c, 4);
        if (c.i == 102 || c.i == 110) interact(c, chestCart, 1);
        if (c.i >= 120 && c.i <= 130 && (c.i - 120) % 2 == 0) interact(c, chestCart, 1);
    }
}
