package oracle;

import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "bedriding" (D196): sleeping while riding ({@code PlayerEntity.trySleep}: {@code if (isRiding()) startRiding(null)}
 * after the checks, so the rider is dismounted, then lies down). At night (the time of day is set to 15000 at 3) the player
 * saddles a pig next to him (slot 0, a saddle) and mounts it; at 20 he right-clicks the head of a bed two blocks away: the
 * dismount (the attach packet, the teleport the client answers), then the sleep packets; at 40 he gets up with the leave-bed
 * packet. Records: as {@link StageBase} ({@code put}, {@code fill}, {@code give}), {@code mobat i:tick i:kind d:x d:y d:z f:yaw}
 * and {@code settime i:tick l:value}. {@code Item.random} is pinned. A second player joins at 40.
 */
final class ScenarioBedriding extends StageBase {
    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    int pig = -1;

    boolean teleported(Object handler) throws Exception {
        java.lang.reflect.Field f = Names.field(ServerPlayNetworkHandler.class, "teleported");
        f.setAccessible(true);
        return f.getBoolean(handler);
    }

    void before(Ctx c) throws Exception {
        if (c.i == 1) PotionUtil.pinItemRandom(c, 195);
        // the standing client answers the server's teleport with its position
        if (c.i > 1 && !teleported(c.conn.listener)) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            // the bed: foot at z + 1, head at z + 2, two blocks east of the player
            put(c, px + 2, py, pz + 1, 26, 0);
            put(c, px + 2, py, pz + 2, 26, 8);
            give(c, 0, 329, 1, 0);
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(90, c.world);
            double x = px + 0.5, y = py, z = pz + 2.5;
            m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
            c.world.addEntity(m);
            pig = m.networkId;
            c.lines.add("mobat i:" + c.i + " i:90 d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)));
        }
        if (c.i == 3) {
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("settime i:" + c.i + " l:15000");
        }
        // the saddle on the pig, then the empty hand mounts it
        if (c.i == 6) selectSlot(c, 0);
        if (c.i == 8) interact(c, pig, 0);
        if (c.i == 12) selectSlot(c, 8);
        if (c.i == 14) interact(c, pig, 0);
        // the bed's head, clicked from the pig
        if (c.i == 20) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + 2, py, pz + 2, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
        // the leave-bed packet
        if (c.i == 40) {
            PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
            pk.id = c.p.networkId;
            pk.action = 3;
            pk.data = 0;
            PlayerProbe.queue(c.conn, c.lines, c.i, pk);
        }
    }
}
