package oracle;

import net.minecraft.entity.living.player.PlayerEntity;

/**
 * Variant "leftwolf" (D225): a wolf whose owner dies and respawns. A wolf (95) tamed by the second player
 * ({@code wtame i:tick i:networkId}: tame, owner "probe2", 20 health) is placed at 120, 11 blocks east of the second player of the first player; the second
 * player stands 1.5 blocks east of the first (42) and follows ScenarioLeftdeath's script: killed at 112 (out-of-world damage), body removed 20 ticks later, respawned at 136. The wolf's follow goal (it walks to its owner when more than 10 blocks
 * away) holds the owner it found by name: the object of the player that died. 170 ticks.
 */
final class ScenarioLeftwolf extends ScenarioLeft {
    int wolf;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) level(c, 30);
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (i == 120) {
            wolf = mob(c, 95, c.p.x + 12.5, py, c.p.z + 0.5);
            net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity w = (net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity) entity(c, wolf);
            w.setTamed(true);
            w.setOwnerName("probe2");
            w.setHealth(20.0F);
            c.lines.add("wtame i:" + i + " i:" + wolf);
        }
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
    }
}
