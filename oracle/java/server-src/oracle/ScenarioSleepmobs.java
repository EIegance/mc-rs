package oracle;

import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "sleepmobs" (parity-read-player 1): {@code PlayerEntity.trySleep} refuses with "You may not rest now, there are
 * monsters nearby" when a {@code MonsterEntity} is within 8 x 5 x 8 blocks of the bed. At night (14000) the player stands next to
 * a bed; six blocks east a glass cell holds one mob after the other (a zombie, creeper, skeleton, spider, cave spider, enderman,
 * zombie pigman, silverfish, witch, blaze: all MonsterEntitys; a slime and a pig: not). For each one: the mob is added at tick
 * s = 10 + 14k, the player right-clicks the bed's head at s + 2, gets up at s + 4 when he lay down, and the mob is removed at
 * s + 6. Records: {@code put}/{@code fill} (tick 2), {@code settime i:tick l:time}, {@code mobat i:tick i:kind d:x d:y d:z f:yaw
 * i:size i:networkId}, {@code mkill i:tick i:networkId}. No second player.
 */
final class ScenarioSleepmobs extends StageBase {
    static final int[] KINDS = {54, 50, 51, 52, 59, 58, 57, 60, 66, 61, 55, 90};

    boolean secondPlayer() {
        return false;
    }

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    boolean teleported(Object handler) throws Exception {
        java.lang.reflect.Field f = Names.field(ServerPlayNetworkHandler.class, "teleported");
        f.setAccessible(true);
        return f.getBoolean(handler);
    }

    net.minecraft.entity.Entity mob;

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i > 1 && !teleported(c.conn.listener)) {
            PlayerProbe.queue(c.conn, c.lines, i, new PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        if (i == 1) {
            c.world.getData().setTimeOfDay(14000L);
            c.lines.add("settime i:" + i + " l:14000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 3, py, pz - 3, px + 9, py + 5, pz + 3, 0);
            fill(c, px - 3, py - 1, pz - 3, px + 9, py - 1, pz + 3, 1);
            // the bed: foot at (px + 1, pz), head at (px + 1, pz + 1) (metadata 0 / 8)
            put(c, px + 1, py, pz, 26, 0);
            put(c, px + 1, py, pz + 1, 26, 8);
            // the cell, six blocks from the bed: glass around a 1 x 3 x 1 hollow
            fill(c, px + 6, py, pz - 1, px + 8, py + 3, pz + 1, 20);
            fill(c, px + 7, py, pz, px + 7, py + 2, pz, 0);
        }
        for (int k = 0; k < KINDS.length; k++) {
            int s = 10 + 14 * k;
            if (i == s) {
                net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(KINDS[k], c.world);
                double x = px + 7.5, y = py, z = pz + 0.5;
                m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
                c.world.addEntity(m);
                mob = m;
                int size = m instanceof net.minecraft.entity.living.mob.monster.SlimeEntity ? ((net.minecraft.entity.living.mob.monster.SlimeEntity) m).getSize() : 0;
                c.lines.add("mobat i:" + i + " i:" + KINDS[k] + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)) + " i:" + size + " i:" + m.networkId);
            }
            if (i == s + 2) {
                PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px + 1, py, pz + 1, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
            }
            if (i == s + 4 && c.p.isSleeping()) {
                PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
                pk.id = c.p.networkId;
                pk.action = 3;
                pk.data = 0;
                PlayerProbe.queue(c.conn, c.lines, i, pk);
            }
            if (i == s + 6) {
                c.lines.add("mkill i:" + i + " i:" + mob.networkId);
                mob.remove();
            }
        }
    }
}
