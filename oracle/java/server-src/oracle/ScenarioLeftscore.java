package oracle;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.SelectSlotPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "leftscore" (T2, N2): the kill credit of a shooter that is gone. The scoreboard has deathCount ("deaths"), totalKillCount
 * ("kills") and playerKillCount ("pk") objectives and the teams red (probe) and blue (probe2), neither allowing friendly fire (5, 6).
 * A stone stage with clear air round the first player (2), a chicken 3 blocks west and 2.5 south of it (4). The second player stands 10
 * blocks east of the first (42) with a bow and arrows (44). Its client draws the bow for 8 ticks twice (64 to 72, 74 to 82), in high lobs
 * at the first player (slow arrows that fall on it about 45 ticks later), then for 20 ticks (84 to 104) and shoots the chicken (a full
 * draw, 4 ticks of flight). The first player's health is set to 1 at 100, and at 105 the second player's connection is lost
 * ({@code p2quit}): the arrows land after that and credit a player object that has left (the chicken: totalKillCount and the
 * mobs-killed statistic; the first player, if a lob hits it: playerKillCount and totalKillCount, "death.attack.arrow" with the team
 * prefixes, the first player's deathCount), the first player's client asks to respawn 3 ticks after its death. The scores are listed
 * at 140 and scoreboard.dat is recorded at 150. 160 ticks.
 */
class ScenarioLeftscore extends SboardBase {
    static final int Q = 105;
    boolean respawned = false;
    int deadTicks = 0;

    void aimAt(Ctx c, PlayerEntity p2, double tx, double tz, float pitch) throws Exception {
        float yaw = ScenarioLeftthrown.yawTo(p2, tx, tz);
        PlayerProbe.queue2(c.conn2, c.lines, c.i, ScenarioLeftthrown.angles(yaw, pitch));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 2026);
        scan(c);
        dirty(c);
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (i == 2) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            fill(c, px - 8, py - 1, pz - 8, px + 16, py - 1, pz + 8, 1);
            fill(c, px - 8, py, pz - 8, px + 16, py + 12, pz + 8, 0);
        }
        console(c, 3, "op probe");
        if (i == 4) D157.place(c, 93, c.p.x - 3.0, MathHelper.floor(c.p.y), c.p.z + 2.5, 0.0F);
        many(c, 5, "/scoreboard objectives add deaths deathCount Deaths", "/scoreboard objectives add kills totalKillCount Kills", "/scoreboard objectives add pk playerKillCount",
                "/scoreboard objectives setdisplay sidebar kills", "/scoreboard objectives setdisplay list deaths");
        many(c, 6, "/scoreboard teams add red", "/scoreboard teams add blue", "/scoreboard teams option red friendlyfire false", "/scoreboard teams option blue friendlyfire false",
                "/scoreboard teams join red probe", "/scoreboard teams join blue probe2");
        if (i == 100) PotionUtil.setHealth(c, 1.0F);
        if (p2 != null) {
            if (i == 41) {
                PlayerProbe.queue2(c.conn2, c.lines, i, new PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
            }
            if (i == 42) {
                p2.setPositionAndAngles(c.p.x + 10.0, c.p.y, c.p.z, 90.0F, 0.0F);
                c.lines.add("p2at i:" + i + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
            }
            if (i == 44) {
                c.lines.add("p2give i:" + i + " i:0 i:261 i:1 i:0");
                p2.inventory.items[0] = new net.minecraft.item.ItemStack(261, 1, 0);
                c.lines.add("p2give i:" + i + " i:9 i:262 i:30 i:0");
                p2.inventory.items[9] = new net.minecraft.item.ItemStack(262, 30, 0);
            }
            if (i >= 42 && i < Q) {
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeBoolean(true);
                net.minecraft.network.packet.Packet mv = new PlayerMovePacket();
                mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue2(c.conn2, c.lines, i, mv);
            }
            // two slow arrows, lobs at the first player (the bow's arrow leaves 1.52 above the feet; the target is its middle)
            if (i == 63 || i == 73) {
                PlayerProbe.queue2(c.conn2, c.lines, i, new SelectSlotPacket(0));
                double dx = p2.x - c.p.x, dz = p2.z - c.p.z;
                aimAt(c, p2, c.p.x, c.p.z, ScenarioLeftthrown.pitchFor(0.96, 0.05, 0.0, Math.sqrt(dx * dx + dz * dz), 0.52, -85.0, -45.0) + (i == 73 ? 0.5F : 0.0F));
            }
            if (i == 64 || i == 74 || i == 84) PlayerProbe.queue2(c.conn2, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 261, 1, 0, 0.0F, 0.0F, 0.0F));
            if (i == 72 || i == 82 || i == 104) PlayerProbe.queue2(c.conn2, c.lines, i, PlayerProbe.hand(5, 0, 0, 0, 0));
            // the fast arrow, at the chicken, aimed when it is released
            if (i == 104) {
                net.minecraft.entity.Entity hen = D157.first(c, net.minecraft.entity.living.mob.passive.animal.ChickenEntity.class);
                double dx = p2.x - hen.x, dz = p2.z - hen.z;
                aimAt(c, p2, hen.x, hen.z, ScenarioLeftthrown.pitchFor(3.0, 0.05, 0.0, Math.sqrt(dx * dx + dz * dz), 1.52 - hen.height * 0.5, -20.0, 10.0));
            }
            if (i == Q) {
                c.lines.add("p2quit i:" + i);
                ((net.minecraft.server.network.handler.ServerPlayNetworkHandler) c.conn2.listener).onDisconnect("disconnect.endOfStream", new Object[0]);
            }
        }
        if (c.p.getHealth() <= 0 && !respawned && ++deadTicks == 3) {
            respawned = true;
            ScenarioSboard2.clientStatus(c, i, false);
        }
        if (i == 140) many(c, i, "/scoreboard players list probe", "/scoreboard players list probe2");
        dump(c, 150);
    }
}
