package oracle;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "pvpdead" (D193): ScenarioPvp, but the dead victim never asks to respawn. Its body is removed 20 ticks after
 * the death ({@code LivingEntity.tickPostDeath}: {@code remove()}); the entity leaves the world's entity list and the
 * tracker ({@code EntityMap.onEntityRemoved}) while its connection, its place in the player lists and its client stay.
 * The second client keeps sending an on-ground move packet every tick up to 195 (the removed player's packet handling is
 * recorded too) and asks to respawn then, 16 ticks after its body was removed (230 ticks). {@code p2state} is recorded from
 * 41 to 178 as in pvp.
 */
final class ScenarioPvpdead extends ScenarioPvp {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 181);
        if (i == 2) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            fill(c, px - 4, py - 1, pz - 4, px + 5, py - 1, pz + 4, 1);
            fill(c, px - 4, py, pz - 4, px + 5, py + 3, pz + 4, 0);
            c.p.inventory.items[1] = new ItemStack(276, 1, 0);
            c.lines.add("give i:" + i + " i:1 i:276 i:1");
        }
        PlayerEntity p2 = second(c);
        if (i == 41) {
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i == 42) {
            p2.setPositionAndAngles(c.p.x + 1.5, c.p.y, c.p.z, 90.0F, 0.0F);
            c.lines.add("p2at i:" + i + " d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z) + " f:" + hexf(p2.yaw) + " f:" + hexf(p2.pitch));
        }
        if (i == 101) {
            p2.inventory.armor[3] = new ItemStack(306, 1, 0);
            p2.inventory.armor[2] = new ItemStack(307, 1, 0);
            p2.inventory.items[0] = new ItemStack(1, 5, 0);
            p2.inventory.items[3] = new ItemStack(260, 3, 0);
            p2.xpLevel = 4;
            c.lines.add("p2xp i:" + i + " i:4");
            c.lines.add("p2armor i:" + i);
        }
        if (p2 != null && i >= 42 && i <= 195) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
        }
        if (i == 102) selectSlot(c, 1);
        if (i == 127) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.action(c.p.networkId, 4));
        for (int h : hitTicks()) {
            if (i == h) interact(c, p2.networkId, 1);
        }
        if (i == 195) {
            // the victim's client asks to respawn 16 ticks after its body was removed
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeByte(1);
            net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
            cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, cs);
        }
        if (p2 != null && i >= 41 && i <= 178) {
            c.lines.add("p2state i:" + i + " f:" + hexf(p2.getHealth()) + " d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z)
                    + " d:" + hex(p2.velocityX) + " d:" + hex(p2.velocityY) + " d:" + hex(p2.velocityZ)
                    + " i:" + p2.invulnerableTimer + " i:" + (p2.inventory.armor[2] == null ? -1 : p2.inventory.armor[2].getMetadata())
                    + " i:" + (p2.inventory.armor[3] == null ? -1 : p2.inventory.armor[3].getMetadata())
                    + " i:" + (c.p.inventory.items[1] == null ? -1 : c.p.inventory.items[1].getMetadata()));
        }
    }
}
