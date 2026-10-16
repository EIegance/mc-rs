package oracle;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "pvp" (D183): a player hits a player. At 2 a stone floor (9 x 9) with clear air above it is set
 * ({@code wfill}) and the player gets a diamond sword in hotbar slot 1 ({@code give}); the static {@code Item.random} is
 * pinned (181). The second player (joined at 40) is put 1.5 blocks east of the first ({@code p2at}, at 42 after its client confirmed the login teleport at 41). The first
 * player punches it at 45 and from 95 to 101 (the spawn protection of 60 ticks ends in between: the first punch it
 * does not refuse hurts), selects the sword at 102 and hits at 123 (8 damage; the armour {@code p2armor} given at 101
 * reduces it), again at 125 (inside the invulnerability window: nothing), starts sprinting at 127 and hits every 12
 * ticks from 135 (the sprint's knockback) until the victim dies (its inventory is dropped, "death.attack.player" goes
 * to both, the killer counts the player kill). The dead body is hit once more at 162 and the victim's client respawns
 * it at 178 (the tick its body would be removed). {@code p2state} records the victim's state before each tick from 41 to 178 (every client sends an
 * on-ground move packet per tick, the second from 42 to 178). The
 * {@code pvp} server property is on (default).
 */
class ScenarioPvp extends Scenario {
    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    static void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    static PlayerEntity second(Ctx c) {
        for (Object o : c.world.players) {
            if (o != c.p) return (PlayerEntity) o;
        }
        return null;
    }

    /** The first tick the victim's blows start; subclasses change the script. */
    int[] hitTicks() {
        return new int[]{45, 95, 96, 97, 98, 99, 100, 101, 123, 125, 135, 147, 159, 162};
    }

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
            // the second client confirms its login teleport (a server player is not moved by its client's packets before)
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i == 42) {
            // 1.5 blocks east of the first player, level with it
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
        if (p2 != null && i >= 42 && i <= 178) {
            // the second client stands still too: an on-ground move packet every tick (a server player only ticks its
            // living state - the invulnerability timer, the regeneration - when its client moves)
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
        if (i == 178) {
            // the victim's client asks to respawn (a dead player that stays is removed after 20 ticks)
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

    @Override
    boolean pnbt() {
        return true;
    }
}
