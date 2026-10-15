package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "beds2" (D208 mutant kills): the only player lies down in a bed at night (14000); a {@code /time set 23999} is run
 * in the tick the sleep timer reaches 100, so the night skip finds the time of day at its last tick (the next morning is the
 * time of day rounded down to 24000 after adding a day: 24000, not 48000). Each tick's time of day is recorded as {@code dt
 * i:tick l:dayTime} (read by hand, not replayed). The probe is an operator through the console; no second player.
 */
final class ScenarioBeds2 extends CmdBase {
    static final int SET_AT = 190;

    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 208);
        console(c, 3, "op probe");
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
        if (i == 10) {
            net.minecraft.item.ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px + 1, py, pz, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.5F));
        }
        // the client echoes the server's teleport (the sleep position) as soon as it is sent
        if (i >= 12) {
            Object handler = c.conn.listener;
            java.lang.reflect.Field f = Names.field(net.minecraft.server.network.handler.ServerPlayNetworkHandler.class, "teleported");
            f.setAccessible(true);
            if (!f.getBoolean(handler)) {
                PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            }
        }
        chat(c, SET_AT, "/time set 23999");
        c.lines.add("dt i:" + i + " l:" + c.world.getData().getTimeOfDay() + " z:" + (c.p.isSleeping() ? 1 : 0) + " z:" + (c.world.isSunny() ? 1 : 0) + " z:" + (c.world.canSkipNight() ? 1 : 0) + " z:" + (c.p.isSleepingLongEnough() ? 1 : 0) + " i:" + c.world.players.size());
    }
}
