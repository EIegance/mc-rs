package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerInputPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "pigride" (D160): a pig on a flat stone stage is saddled (the saddle item on it), ridden by the player holding a carrot
 * on a stick (the pig follows the rider's yaw, builds up speed, jumps a one-block step in its way), boosted with the stick
 * (a right-click in the air wears it by 7), turned around, and left by sneaking. Recorded as {@code mob} (placeMobs),
 * {@code fill}, {@code give i:slot i:id i:count}. A second player watches from 40.
 */
final class ScenarioPigride extends Scenario {
    int px, py, pz;
    double[] at;
    boolean answer;
    int pig = -1;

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
        if (answer) {
            at = new double[]{c.p.x, c.p.y, c.p.z};
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(at[0], at[1], at[1] + 1.62, at[2], c.p.yaw, c.p.pitch, true));
            answer = false;
        } else {
            standStill(c);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 14, py, pz - 14, px + 14, py + 4, pz + 14, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 14, py - 1, pz + 14, 1);
            // a one-block step across the way east
            fill(c, px + 8, py, pz - 6, px + 8, py, pz + 6, 1);
            // the pig, 5 blocks east, comes to the player holding the stick (it walks: its speed is set)
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(90, c.world);
            m.setPositionAndAngles(px + 5.5, py, pz + 0.5, 0.0F, 0.0F);
            c.world.addEntity(m);
            pig = m.networkId;
            c.lines.add("mob i:90 d:" + Long.toHexString(Double.doubleToRawLongBits(px + 5.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) py))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(pz + 0.5)) + " f:0");
            give(c, 0, 329, 1);
            give(c, 1, 398, 1);
        }
        if (i == 3) selectSlot(c, 1);
        if (i == 50) selectSlot(c, 0);
        if (i == 52) interact(c, pig, 0);
        if (i == 54) selectSlot(c, 1);
        if (i == 56) {
            interact(c, pig, 0);
            answer = true;
        }
        if (i == 58) look(c, 270.0F, 0.0F);
        if (i == 110 || i == 170 || i == 190) useAir(c, 398);
        if (i == 175) look(c, 180.0F, 0.0F);
        if (i == 220) look(c, 90.0F, 10.0F);
        if (i == 255) look(c, 0.0F, 0.0F);
        if (i == 270) input(c, 0.0F, 0.0F, false, true);
        if (i == 271) answer = true;
        if (i == 272) input(c, 0.0F, 0.0F, false, false);
    }
}
