package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.util.math.MathHelper;

/**
 * The base of the "X that left the world" scenarios (D225): a mob or a player that something still holds a reference to
 * leaves the world (a mob's {@code remove()}, the second player's connection lost). A stone floor with clear air above
 * ({@code wfill}) is set at 2 around the first player, mobs are made with {@code cmob i:tick i:kind d:x d:y d:z i:networkId}
 * and removed with {@code mkill i:tick i:networkId}; the second player ({@link #second}) is put beside the first at 42
 * ({@code p2at}), sends a move packet every tick and may lose its connection at a tick ({@code p2quit}).
 */
abstract class ScenarioLeft extends Scenario {
    int px, py, pz;

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    /** At 2: the floor (stone, 8 thick) and the clear air (22 high) from -r to +r around the first player. */
    void level(Ctx c, int r) {
        px = MathHelper.floor(c.p.x);
        py = MathHelper.floor(c.p.y);
        pz = MathHelper.floor(c.p.z);
        ScenarioPvp.fill(c, px - r, py - 8, pz - r, px + r, py - 1, pz + r, 1);
        ScenarioPvp.fill(c, px - r, py, pz - r, px + r, py + 22, pz + r, 0);
    }

    int mob(Ctx c, int kind, double x, double y, double z) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("cmob i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + m.networkId);
        return m.networkId;
    }

    void kill(Ctx c, int networkId) {
        net.minecraft.entity.Entity e = entity(c, networkId);
        if (e == null) throw new IllegalStateException("no entity " + networkId);
        e.remove();
        c.lines.add("mkill i:" + c.i + " i:" + networkId);
    }

    /** The second player: put at (dx, dz) from the first at {@code at}, a move packet per tick, connection lost before {@code quitAt}. */
    void second(Ctx c, int at, double dx, double dz, int quitAt) throws Exception {
        int i = c.i;
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 == null) return;
        if (i == 41) {
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i == at) {
            p2.setPositionAndAngles(c.p.x + dx, c.p.y, c.p.z + dz, 90.0F, 0.0F);
            c.lines.add("p2at i:" + i + " d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
        }
        if (i >= 42 && i < quitAt) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
        }
        if (i == quitAt) {
            c.lines.add("p2quit i:" + i);
            ((ServerPlayNetworkHandler) c.conn2.listener).onDisconnect("disconnect.endOfStream", new Object[0]);
        }
    }
}
