package oracle;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "pvpbow" (D183): a player shoots a player with a bow (the server property {@code pvp} is on; the variant
 * "pvpbowoff" is the same script with {@code pvp=false}: the arrows fly through). At 2 a stone floor with clear air above
 * it is set ({@code wfill}) and the shooter gets a bow and eight arrows ({@code give}); {@code Item.random} is pinned
 * (95). The second player (joined at 40; its client confirms the login teleport at 41) is put 4.5 blocks west of the
 * shooter at 42 ({@code p2at}). The shooter draws the bow for 20 ticks and releases at 64 (the victim is spawn
 * protected: the arrow bounces off), then draws and releases every 20 ticks from 110 (the victim wears iron armour from
 * 101, {@code p2armor}): each arrow that hits tells the shooter (game event 6) and the victim may die ("death.attack.arrow";
 * its client respawns it three ticks after). {@code p2state} records the victim's state before each tick from 41 until
 * its respawn.
 */
class ScenarioPvpbow extends Scenario {
    boolean respawned = false;
    int deadTicks = 0;
    int respawnTick = 0;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 95);
        if (i == 2) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            ScenarioPvp.fill(c, px - 8, py - 1, pz - 4, px + 4, py - 1, pz + 4, 1);
            ScenarioPvp.fill(c, px - 8, py, pz - 4, px + 4, py + 3, pz + 4, 0);
            c.p.inventory.items[0] = new ItemStack(261, 1, 0);
            c.p.inventory.items[1] = new ItemStack(262, 8, 0);
            c.lines.add("give i:2 i:0 i:261 i:1");
            c.lines.add("give i:2 i:1 i:262 i:8");
        }
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (i == 41) {
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i == 42) {
            p2.setPositionAndAngles(c.p.x - 4.5, c.p.y, c.p.z, 90.0F, 0.0F);
            c.lines.add("p2at i:" + i + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
        }
        if (i == 101) {
            p2.inventory.armor[3] = new ItemStack(306, 1, 0);
            p2.inventory.armor[2] = new ItemStack(307, 1, 0);
            p2.inventory.items[0] = new ItemStack(1, 5, 0);
            p2.inventory.items[3] = new ItemStack(260, 3, 0);
            // hurt (the second arrow that hits kills it)
            p2.setHealth(14.0F);
            c.lines.add("p2health i:" + i + " f:" + ScenarioPvp.hexf(p2.getHealth()));
            c.lines.add("p2armor i:" + i);
        }
        // the victim's client stands still until it respawns
        if (p2 != null && i >= 42 && !respawned) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
        }
        // the shooter aims at the victim's middle when it draws, and holds the bow's use for 20 ticks
        if (i == 43 || i == 109 || i == 131 || i == 153 || i == 175) ScenarioBow.aim(c, p2);
        if (i == 44 || i == 110 || i == 132 || i == 154 || i == 176) ScenarioBow.useBow(c);
        if (i == 64 || i == 130 || i == 152 || i == 174 || i == 196) ScenarioBow.release(c);
        if (p2 != null && p2.getHealth() <= 0 && !respawned && ++deadTicks == 3) {
            respawned = true;
            respawnTick = i;
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeByte(1);
            net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
            cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, cs);
        }
        if (p2 != null && i >= 41 && !(respawned && i > respawnTick)) {
            c.lines.add("p2state i:" + i + " f:" + ScenarioPvp.hexf(p2.getHealth()) + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z)
                    + " d:" + ScenarioPvp.hex(p2.velocityX) + " d:" + ScenarioPvp.hex(p2.velocityY) + " d:" + ScenarioPvp.hex(p2.velocityZ)
                    + " i:" + p2.invulnerableTimer + " i:" + (p2.inventory.armor[2] == null ? -1 : p2.inventory.armor[2].getMetadata())
                    + " i:" + (p2.inventory.armor[3] == null ? -1 : p2.inventory.armor[3].getMetadata())
                    + " i:" + (c.p.inventory.items[1] == null ? -1 : c.p.inventory.items[1].size));
        }
    }
}
