package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "kicksleep" (parity-read-player 6): {@code ServerPlayNetworkHandler.disconnect(reason)} runs
 * {@code ServerPlayerEntity.onDisconnect()}, which wakes a sleeping player ({@code wakeUp(true, false, false)}: the animation 3, the
 * bed free again, the teleport) before the 255 packet is sent. The only player lies down in a bed at night (14000, set at 8; right-click
 * at 10) and is kicked from the console at 30 ({@code kick probe}). The rest of the run has nothing left to record. Records: {@code put},
 * {@code fill}, {@code settime}, {@code console}. No second player.
 */
final class ScenarioKicksleep extends CmdBase {
    static final int KICK = 30;

    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i > KICK + 1) return;
        net.minecraft.server.entity.living.player.ServerPlayerEntity m = ScenarioDims.me(c);
        java.lang.reflect.Field f = Names.field(net.minecraft.server.network.handler.ServerPlayNetworkHandler.class, "teleported");
        f.setAccessible(true);
        if (i > 1 && !f.getBoolean(c.conn.listener)) {
            PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(m.x, m.y, m.y + 1.62, m.z, m.yaw, m.pitch, true));
        } else {
            standStill(c);
        }
        if (i == 1) PotionUtil.pinItemRandom(c, 208);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 3, py - 1, pz - 3, px + 3, py - 1, pz + 3, 1);
            fill(c, px - 3, py, pz - 3, px + 3, py + 3, pz + 3, 0);
            put(c, px + 1, py, pz, 26, 0);
            put(c, px + 1, py, pz + 1, 26, 8);
        }
        if (i == 8) {
            c.world.getData().setTimeOfDay(14000L);
            c.lines.add("settime i:" + i + " l:14000");
        }
        if (i == 10) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px + 1, py, pz, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
        console(c, KICK, "kick probe");
    }
}
