package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerInputPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "boats" (D160): a pond (9 x 9, two deep, stone around it). The player looks at the water and puts a boat on it
 * (a second boat is refused: the first is in the way), gets in, and sails with the forward input, steering by turning
 * (south, west, north, east) into the east shore: the boat breaks on the hit (planks and sticks) and the player is left
 * swimming. A second boat is put on the shore and ridden on land, the player sneaks out and punches it until it breaks.
 * Recorded as {@code put}, {@code fill}, {@code give i:slot i:id i:count}. A second player watches from 40.
 */
final class ScenarioBoats extends Scenario {
    int px, py, pz;
    double[] at;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void give(Ctx c, int slot, int id, int count) {
        c.p.inventory.items[slot] = new ItemStack(id, count, 0);
        c.lines.add("give i:" + slot + " i:" + id + " i:" + count);
    }

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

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

    void useAir(Ctx c, int id) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, id, 1, 0, 0.0F, 0.0F, 0.0F));
    }

    /** The client answers the server's teleport with its position at the target. */
    void answerTeleport(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(at[0], at[1], at[1] + 1.62, at[2], c.p.yaw, c.p.pitch, true));
    }

    int boat = -1;
    boolean answer;
    float yaw = 0.0F;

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
        int i = c.i;
        // a teleport of the previous tick (a mount or a dismount) is answered
        if (answer) {
            at = new double[]{c.p.x, c.p.y, c.p.z};
            answerTeleport(c);
            answer = false;
        } else {
            standStill(c);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 10, py - 3, pz + 1, px + 10, py + 4, pz + 14, 0);
            fill(c, px - 10, py - 4, pz + 1, px + 10, py - 1, pz + 14, 1);
            fill(c, px - 4, py - 3, pz + 3, px + 4, py - 1, pz + 11, 9);
            give(c, 0, 333, 1);
            give(c, 1, 333, 1);
        }
        if (i == 4) look(c, 0.0F, 20.0F);
        if (i == 6) useAir(c, 333);
        if (i == 8) selectSlot(c, 1);
        if (i == 9) useAir(c, 333);
        if (i == 10) {
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.vehicle.BoatEntity) boat = ((net.minecraft.entity.Entity) o).networkId;
            }
            interact(c, boat, 0);
            answer = true;
        }
        // sailing: south, west, north, east
        if (i >= 12 && i < 150) {
            if (i == 12) yaw = 0.0F;
            if (i == 38) yaw = 90.0F;
            if (i == 58) yaw = 180.0F;
            if (i == 74) yaw = 270.0F;
            if (i == 12 || i == 38 || i == 58 || i == 74) look(c, yaw, 0.0F);
            input(c, 0.0F, 1.0F, false, false);
        }
        // the second boat: on the shore (looking down at the stone), ridden, left by sneaking, punched to pieces
        if (i == 160) {
            look(c, 270.0F, 40.0F);
        }
        if (i == 162) useAir(c, 333);
        if (i == 164) {
            boat = -1;
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.vehicle.BoatEntity) boat = ((net.minecraft.entity.Entity) o).networkId;
            }
            if (boat >= 0) {
                interact(c, boat, 0);
                answer = true;
            }
        }
        if (boat >= 0 && i >= 166 && i < 190) input(c, 0.0F, 1.0F, false, false);
        if (boat >= 0 && i == 190) {
            input(c, 0.0F, 0.0F, false, true);
        }
        if (boat >= 0 && i == 191) answer = true;
        if (boat >= 0 && i == 192) input(c, 0.0F, 0.0F, false, false);
        if (boat >= 0 && i >= 200 && i <= 208 && (i - 200) % 2 == 0) interact(c, boat, 1);
    }
}
