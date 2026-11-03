package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerInputPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "carts" (D160): a ring of rails (a hill on one edge: two slopes; four curves) on a stone floor. The player puts a
 * minecart on a rail, gets in, faces east and holds forward (the cart starts when it is slower than 0.01 and a rider pushes),
 * rides a lap or two, sneaks out, and punches the cart until it breaks (a minecart item drops). Blocks are recorded as
 * {@code put i:x i:y i:z i:id i:meta i:flags} / {@code fill i:x0 y0 z0 x1 y1 z1 i:id}, the stacks given as
 * {@code give i:slot i:id i:count}. A second player watches from 40.
 */
final class ScenarioCarts extends Scenario {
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

    /** A right-click on a block face with the held item. */
    void click(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.5F));
    }

    void turn(Ctx c, float yaw) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = 0.0F;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    /** What the client sends each tick while it rides: the steering input. */
    void input(Ctx c, float side, float forward, boolean jump, boolean sneak) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeFloat(side);
        o.writeFloat(forward);
        o.writeBoolean(jump);
        o.writeBoolean(sneak);
        PlayerInputPacket pk = new PlayerInputPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void action(Ctx c, int action) throws Exception {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = action;
        pk.data = 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    int cartId = -1;

    /** What the client answers to the server's teleport (it sets its position there and says so). */
    void answerTeleport(Ctx c, double[] at) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(at[0], at[1], at[1] + 1.62, at[2], c.p.yaw, c.p.pitch, true));
    }

    double[] at;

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
        // the client answers a teleport (a mount or a dismount sends one) with its position at the target: at 11 for the
        // mount at 10, at 151 for the dismount at 150
        if (c.i == 10 || c.i == 151) at = new double[]{c.p.x, c.p.y, c.p.z};
        if (c.i == 11 || c.i == 151) answerTeleport(c, at);
        else standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 8, py, pz + 2, px + 8, py + 4, pz + 13, 0);
            fill(c, px - 8, py - 1, pz + 2, px + 8, py - 1, pz + 13, 1);
            // the ring: north edge z + 4 (x - 5 .. x + 5), east x + 5, south z + 10, west x - 5; flat rails first
            for (int x = px - 5; x <= px + 5; x++) {
                if (x < px - 1 || x > px + 1) put(c, x, py, pz + 4, 66, 0, 3);
                put(c, x, py, pz + 10, 66, 0, 3);
            }
            for (int z = pz + 5; z <= pz + 9; z++) {
                put(c, px + 5, py, z, 66, 0, 3);
                put(c, px - 5, py, z, 66, 0, 3);
            }
            // the hill on the north edge: stone and rails one up
            for (int x = px - 1; x <= px + 1; x++) {
                put(c, x, py, pz + 4, 1, 0, 3);
                put(c, x, py + 1, pz + 4, 66, 0, 3);
            }
            give(c, 0, 328, 1);
        }
        // the cart goes on the north edge's west end
        if (c.i == 4) click(c, px - 3, py, pz + 4, 1);
        if (c.i == 8) turn(c, -90.0F);
        if (c.i == 10) {
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.vehicle.MinecartEntity) cartId = ((net.minecraft.entity.Entity) o).networkId;
            }
            interact(c, cartId, 0);
        }
        // riding: the input every tick
        if (c.i >= 12 && c.i < 150) input(c, 0.0F, c.i < 70 ? 1.0F : 0.0F, false, false);
        if (c.i == 150) {
            input(c, 0.0F, 0.0F, false, true);
            action(c, 1);
        }
        if (c.i == 152) action(c, 2);
        // punch the cart until it breaks (the damage fades by 1 a tick)
        if (c.i >= 190 && c.i <= 198 && (c.i - 190) % 2 == 0) interact(c, cartId, 1);
    }
}
