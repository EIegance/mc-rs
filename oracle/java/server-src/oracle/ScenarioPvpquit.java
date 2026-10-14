package oracle;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.entity.vehicle.BoatEntity;
import net.minecraft.network.packet.PlayerInteractEntityPacket;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "pvpquit" (D183): a player leaves the game while riding. At 2 a stone floor with clear air above it is set
 * ({@code wfill}) and a boat is placed 3.5 blocks west of the first player ({@code boatat}). The second player (joined at
 * 40; its client confirms the login teleport at 41) is put 1.5 blocks west of the first at 42 ({@code p2at}) and
 * right-clicks the boat at 60 (it boards); its client then sends a move packet every tick. Its connection is lost
 * between ticks 89 and 90 ({@code p2quit}): {@code PlayerManager.remove} saves it (with the {@code Riding}
 * compound), removes the boat at once, and the player gets off the removed boat (the attach and teleport packets go
 * to the connection that is going away); the first player sees the boat and the player vanish. {@code p2state} records
 * the second player's state before each tick from 41 to 89. 130 ticks.
 */
final class ScenarioPvpquit extends Scenario {
    BoatEntity boat;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (i == 1) PotionUtil.pinItemRandom(c, 183);
        if (i == 2) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            ScenarioPvp.fill(c, px - 8, py - 1, pz - 4, px + 4, py - 1, pz + 4, 1);
            ScenarioPvp.fill(c, px - 8, py, pz - 4, px + 4, py + 3, pz + 4, 0);
            double bx = c.p.x - 3.5, by = c.p.y, bz = c.p.z;
            boat = new BoatEntity(c.world, bx, by, bz);
            c.world.addEntity(boat);
            c.lines.add("boatat i:" + i + " d:" + ScenarioPvp.hex(bx) + " d:" + ScenarioPvp.hex(by) + " d:" + ScenarioPvp.hex(bz));
        }
        if (i == 41) {
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i == 42) {
            p2.setPositionAndAngles(c.p.x - 1.5, c.p.y, c.p.z, 90.0F, 0.0F);
            c.lines.add("p2at i:" + i + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
        }
        if (p2 != null && i >= 42 && i < 90) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
        }
        if (i == 60) {
            PlayerInteractEntityPacket pie = new PlayerInteractEntityPacket();
            pie.playerId = p2.networkId;
            pie.targetId = boat.networkId;
            pie.action = 0;
            PlayerProbe.queue2(c.conn2, c.lines, i, pie);
        }
        if (p2 != null && i >= 41 && i < 90) {
            c.lines.add("p2state i:" + i + " f:" + ScenarioPvp.hexf(p2.getHealth()) + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z)
                    + " d:" + ScenarioPvp.hex(p2.velocityX) + " d:" + ScenarioPvp.hex(p2.velocityY) + " d:" + ScenarioPvp.hex(p2.velocityZ)
                    + " i:" + p2.invulnerableTimer + " i:-1 i:-1 i:" + (p2.vehicle == null ? -1 : p2.vehicle.networkId));
        }
        if (i == 90) {
            c.lines.add("p2quit i:" + i);
            ((ServerPlayNetworkHandler) c.conn2.listener).onDisconnect("disconnect.endOfStream", new Object[0]);
        }
    }
}
