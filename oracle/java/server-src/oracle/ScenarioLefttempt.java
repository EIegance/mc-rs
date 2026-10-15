package oracle;

import net.minecraft.entity.living.player.PlayerEntity;

/**
 * Variant "lefttempt" (D225): a wild ocelot (98) tempted by raw fish (the second player holds one from 100, the ocelot is placed 6.5
 * blocks west of the first player at 100); the second player is killed at 112 (out-of-world damage), its body removed 20 ticks later, respawned at 136. The ocelot's tempt goal ({@code
 * scaredByPlayerMovement}) reads the player it holds, the object that left, before it looks for a new one. 170 ticks.
 */
final class ScenarioLefttempt extends ScenarioLeft {
    int ocelot;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) level(c, 30);
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 != null) {
            if (i == 100) {
                p2.inventory.items[0] = new net.minecraft.item.ItemStack(349, 1, 0);
                c.lines.add("p2give i:" + i + " i:0 i:349 i:1 i:0");
                ocelot = mob(c, 98, c.p.x - 6.5, py, c.p.z + 0.5);
            }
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
