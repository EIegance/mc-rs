package oracle;

import net.minecraft.entity.living.player.PlayerEntity;

/**
 * Variant "leftdeath" (D22x): a creeper whose target dies and respawns. At night (15000 at 1) the second player stands 1.5
 * blocks east of the first (42); a creeper is placed 6 blocks east of the first player at 100 and targets the second (the nearer),
 * walks up and starts to swell. The second player is killed at 112 ({@code pkill}: out-of-world damage), its body is removed 20 ticks later, its client asks to
 * respawn at 136 (a new player object takes its place; the old one, the creeper's target, is moved by the respawn teleport),
 * and the creeper explodes at about 140 with the ignite goal holding the old object. 170 ticks.
 */
final class ScenarioLeftdeath extends ScenarioLeft {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) c.world.getData().setTimeOfDay(15000L);
        if (i == 2) level(c, 24);
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 != null) {
            if (i == 41) {
                PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
            }
            if (i == 42) {
                p2.setPositionAndAngles(c.p.x + 1.5, c.p.y, c.p.z, 90.0F, 0.0F);
                c.lines.add("p2at i:" + i + " d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
            }
            if (i >= 42 && i <= 170) {
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeBoolean(true);
                net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue2(c.conn2, c.lines, i, mv);
            }
            if (i == 112) {
                boolean took = p2.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
                c.lines.add("pkill i:" + i + " z:" + (took ? 1 : 0));
            }
            if (i == 136) {
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeByte(1);
                net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
                cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue2(c.conn2, c.lines, i, cs);
            }
        }
        if (i == 100) mob(c, 50, c.p.x + 6.0, py, c.p.z + 0.5);
    }
}
