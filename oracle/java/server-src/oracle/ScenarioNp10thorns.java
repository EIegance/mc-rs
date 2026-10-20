package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.projectile.ArrowEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "np10thorns" (NP10): thorns damage to the shooter of an arrow that is a PLAYER who has left the world. As {@link
 * ScenarioNp9thorns} (the first player in an iron chestplate with thorns VII, the enchantment Random pinned, a stone stage, the
 * night), with the second player (joined at 40, put 10 blocks south of the first at 42) as the shooter: at 72 he shoots an arrow (made
 * by hand, {@code dispense}) at the first player from 4 blocks away ({@code nparrow}). Between ticks 72 and 73 his connection is lost
 * ({@code p2quit}: {@code PlayerManager.remove} saves him and removes the object from the world); the arrow hits the first player two
 * ticks later and his thorns hurt the removed player object (its hurt sound, its Random, a hurt that reaches the removed handler).
 * Subclass "np10thorns2": he does not leave, he dies instead ({@code p2health 0}) and his client asks to respawn in the same tick; the
 * arrow's shooter is the dead body of the world he is removed from at the respawn.
 */
class ScenarioNp10thorns extends WitherBase {
    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    /** Whether the shooter's connection is lost (otherwise he dies and respawns). */
    boolean quit() {
        return true;
    }

    /** An arrow made by hand and shot (shooter: the network id of the player). */
    void arrow(Ctx c, double x, double y, double z, double dx, double dy, double dz, float force, float scale, int shooter) {
        ArrowEntity a = new ArrowEntity(c.world, x, y, z);
        a.dispense(dx, dy, dz, force, scale);
        a.shooter = entity(c, shooter);
        c.world.addEntity(a);
        c.lines.add("nparrow i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(dx) + " d:" + hex(dy) + " d:" + hex(dz)
                + " f:" + hexf(force) + " f:" + hexf(scale) + " i:" + shooter);
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 1) {
            difficulty(c, 2);
            c.world.getGameRules().set("mobGriefing", "false");
            c.lines.add("rule i:1 i:0");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
            D197.pinEnchantRandom(c, 2331L);
        }
        net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
        if (i == 41) {
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        // the second player (joined at 40) 10 blocks south of the first
        if (i == 42) {
            p2.setPositionAndAngles(c.p.x, c.p.y, c.p.z + 10.0, 0.0F, 0.0F);
            c.lines.add("p2at i:42 d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z) + " f:" + hexf(p2.yaw) + " f:" + hexf(p2.pitch));
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 10, py, pz - 14, px + 40, py + 14, pz + 14, 0);
            fill(c, px - 10, py - 1, pz - 14, px + 40, py - 1, pz + 14, 1);
            put(c, px, py - 1, pz, 7, 0);
        }
        if (i == 3) armor(c, 2, 307, 7, 7);
        if (i == 72) {
            arrow(c, px + 4.5, py + 1.0, pz + 0.5, -1.0, 0.0, 0.0, 1.5F, 0.0F, p2.networkId);
            if (!quit()) {
                p2.setHealth(0.0F);
                c.lines.add("p2health i:" + i + " f:" + hexf(0.0F));
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeByte(1);
                net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
                cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue2(c.conn2, c.lines, i, cs);
            }
        }
        if (i == 73 && quit()) {
            c.lines.add("p2quit i:" + i);
            ((net.minecraft.server.network.handler.ServerPlayNetworkHandler) c.conn2.listener).onDisconnect("disconnect.endOfStream", new Object[0]);
        }
        if (i >= 10 && i % 10 == 0 && c.p.invulnerableTimer < 18) PotionUtil.setHealth(c, 20.0F);
    }
}
