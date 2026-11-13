package oracle;

import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;

/**
 * Variant "advrespawn" (parity-read-player 3; suite worldadvrespawn with {@code gamemode=2}): the level's default game mode is
 * adventure, so {@code new ServerPlayerEntity} does not scatter the player around the world spawn point (no draws of its Random, no
 * surface height): every respawn puts it on the spawn block exactly. The operator kills itself ({@code /kill}) at 5, 45 and 85 and
 * asks to respawn 25 ticks later (client status 1). The client answers each teleport with the position the server put it at. The
 * game mode of the level is recorded as {@code gmprop i:id}. No second player.
 */
final class ScenarioAdvrespawn extends CmdBase {
    boolean secondPlayer() {
        return false;
    }

    boolean teleported(Object handler) throws Exception {
        java.lang.reflect.Field f = Names.field(ServerPlayNetworkHandler.class, "teleported");
        f.setAccessible(true);
        return f.getBoolean(handler);
    }

    void respawnPacket(Ctx c, int status) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeByte(status);
        net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
        cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, cs);
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        net.minecraft.server.entity.living.player.ServerPlayerEntity m = ScenarioDims.me(c);
        if (i > 1 && !teleported(c.conn.listener)) {
            PlayerProbe.queue(c.conn, c.lines, i, new PlayerMovePacket.PositionAndAngles(m.x, m.y, m.y + 1.62, m.z, m.yaw, m.pitch, true));
        } else {
            standStill(c);
        }
        if (i == 1) {
            c.lines.add("gmprop i:" + c.server.getDefaultGameMode().getId());
            PotionUtil.pinItemRandom(c, 208);
        }
        console(c, 3, "op probe");
        for (int k = 0; k < 3; k++) {
            chat(c, 5 + 40 * k, "/kill");
            if (i == 30 + 40 * k) respawnPacket(c, 1);
        }
    }
}
