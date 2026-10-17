package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "combatpanics" (Q1b): the combat paths that used to stop the port. Hard difficulty, night, a stone platform (25 x 25,
 * clear above) with three sealed cells (A north-east, B north-west, C south-west). {@code Item.random} (197) and
 * {@code EnchantmentHelper.RANDOM} (1971) are pinned. The first player ("probe") wears an iron helmet with thorns I and an iron
 * chestplate with thorns III, holds an iron sword; its health is set to 20 every 10 ticks. The second player (joined at 40) is
 * put into cell C at 42 and sends on-ground move packets from then on.
 * <ul>
 * <li>50 to 195, zombies hurt by thorns on hard: a leader zombie (reinforcement chance 0.5 to 0.75) and a plain one walk up and hit
 * the player: every hit that hurts rolls the thorns (45 %) on the zombie's Random; a thorns blow hurts the zombie through its own
 * takeDamage (the walk target, the reinforcements). At 195 every zombie is removed ({@code mkill}).</li>
 * <li>200 to 335, zombie pigmen: three (initialized), one within reach; the player hits it at 215 (the pigmen within 32 blocks
 * get angry), the angry ones hit back and the thorns hurt them (a player's thorns anger the pigmen around again). Removed at 335.</li>
 * <li>340 to 455, a skeleton with an iron sword (Fire Aspect II, Knockback II) walks up and hits the player: knockback, the
 * player set alight for 8 seconds (fire protection would shorten it), the thorns on the skeleton. Removed at 455.</li>
 * <li>460 to 570, in the cells: a zombie with a Fire Aspect II / Knockback II sword and a villager (A); a leader zombie and a
 * villager in thorns armour (B): the zombie hits the villager (knockback, the fire, the thorns hurting the zombie on hard).</li>
 * <li>575 to 720, wolves and two players: a wolf tamed by the first player and one by the second (575); the second player is
 * put beside the first (577). The first hits the second (585, 600, 612: its wolf bites the second player), the second hits the
 * first (630, 645: the first's wolf bites the second, the second's wolf bites the first), the first hits the second's wolf (660,
 * 672: its wolf bites that wolf, which fights back). pvp is on.</li>
 * </ul>
 */
final class ScenarioCombatpanics extends Scenario {
    int px, py, pz;
    int wolf1 = -1, wolf2 = -1;

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    /** {@code armor i:tick i:slot i:id i:n (i:ench i:level)*}: a worn piece of the first player. */
    void armor(Ctx c, int slot, int id, int... ench) {
        net.minecraft.item.ItemStack s = new net.minecraft.item.ItemStack(id, 1, 0);
        StringBuilder sb = new StringBuilder("armor i:" + c.i + " i:" + slot + " i:" + id + " i:" + ench.length / 2);
        for (int k = 0; k < ench.length; k += 2) {
            s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench[k]], ench[k + 1]);
            sb.append(" i:").append(ench[k]).append(" i:").append(ench[k + 1]);
        }
        c.p.inventory.armor[slot] = s;
        c.lines.add(sb.toString());
    }

    void killAll(Ctx c, Class<?> cls) {
        for (Entity e : D157.all(c, cls)) {
            if (e.removed) continue;
            e.remove();
            c.lines.add("mkill i:" + c.i + " i:" + e.networkId);
        }
    }

    void tame(Ctx c, int nid, String owner) {
        net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity w = (net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity) entity(c, nid);
        w.setTamed(true);
        w.setOwnerName(owner);
        w.setHealth(20.0F);
        if (owner.equals("probe")) {
            c.lines.add("wtame i:" + c.i + " i:" + nid);
        } else {
            c.lines.add("wtame2 i:" + c.i + " i:" + nid + " " + D197.hex(owner));
        }
    }

    /** The second player attacks an entity (the swing, then the use-entity packet). */
    void interact2(Ctx c, PlayerEntity p2, int target) throws Exception {
        PlayerProbe.queue2(c.conn2, c.lines, c.i, new net.minecraft.network.packet.EntityAnimationPacket(p2, 1));
        net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
        pie.playerId = p2.networkId;
        pie.targetId = target;
        pie.action = 1;
        PlayerProbe.queue2(c.conn2, c.lines, c.i, pie);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            c.world.difficulty = 3;
            c.lines.add("hdiff i:1 i:3");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
            PotionUtil.pinItemRandom(c, 197);
            D197.pinEnchantRandom(c, 1971L);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 12, py, pz - 12, px + 12, py + 8, pz + 12, 0, 0);
            D172.fill(c, px - 12, py - 1, pz - 12, px + 12, py - 1, pz + 12, 1, 0);
            // cell A is 7 x 7 (a knocked-back villager does not hit a wall at once), B and C are 3 x 3
            D172.fill(c, px + 4, py, pz - 12, px + 12, py + 3, pz - 4, 1, 0);
            D172.fill(c, px + 5, py, pz - 11, px + 11, py + 2, pz - 5, 0, 0);
            int[][] cells = {{-8, -8}, {-8, 8}};
            for (int[] k : cells) {
                D172.fill(c, px + k[0] - 2, py, pz + k[1] - 2, px + k[0] + 2, py + 3, pz + k[1] + 2, 1, 0);
                D172.fill(c, px + k[0] - 1, py, pz + k[1] - 1, px + k[0] + 1, py + 2, pz + k[1] + 1, 0, 0);
            }
            c.p.inventory.items[0] = new net.minecraft.item.ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
            armor(c, 3, 306, 7, 1);
            armor(c, 2, 307, 7, 3);
        }
        // (not right after a blow: the port's synced health is a diff against what was sent, the original's a dirty flag, and a
        // health of 19 set by a blow and 20 by the reset between two flushes is one only in the original)
        if (i >= 10 && i % 10 == 0 && c.p.invulnerableTimer < 18) PotionUtil.setHealth(c, 20.0F);

        PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 != null) {
            if (i == 41) {
                PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
            }
            if (i == 42 || i == 577) {
                // cell C at 42; beside the first player (1.5 blocks east, as the pvp scenario) at 577
                if (i == 42) p2.setPositionAndAngles(px - 8 + 0.5, py, pz + 8 + 0.5, 90.0F, 0.0F);
                else p2.setPositionAndAngles(c.p.x + 1.5, c.p.y, c.p.z, 90.0F, 0.0F);
                c.lines.add("p2at i:" + i + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
            }
            if (i >= 42) {
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeBoolean(true);
                net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue2(c.conn2, c.lines, i, mv);
            }
            if (i >= 580 && i % 6 == 0 && p2.invulnerableTimer < 18) {
                p2.setHealth(20.0F);
                c.lines.add("p2health i:" + i + " f:" + hexf(20.0F));
            }
        }

        // zombies on hard, hurt by the player's thorns
        if (i == 50) {
            D172.make(c, 54, px - 1.5, py, pz + 5.5, 0.0F, 0, true);
            D172.leaderZombie(c, px + 1.5, py, pz + 5.5, 0.0F);
        }
        if (i == 195) killAll(c, net.minecraft.entity.living.mob.monster.ZombieEntity.class);

        // zombie pigmen
        if (i == 200) {
            D172.make(c, 57, px + 1.5, py, pz + 1.5, 0.0F, 0, true);
            D172.make(c, 57, px - 3.5, py, pz + 4.5, 0.0F, 0, true);
            D172.make(c, 57, px + 5.5, py, pz + 3.5, 0.0F, 0, true);
        }
        if (i == 215) D172.hitNearest(this, c, net.minecraft.entity.living.mob.monster.ZombiePigmanEntity.class, 3.0);
        if (i == 335) killAll(c, net.minecraft.entity.living.mob.monster.ZombiePigmanEntity.class);

        // a skeleton with a Fire Aspect / Knockback sword
        if (i == 340) {
            D197.mob(c, 51, px + 5.5, py, pz + 0.5, 90.0F, D197.piece(0, 267, 0).e(20, 2).e(19, 2));
        }
        if (i == 455) killAll(c, net.minecraft.entity.living.mob.monster.SkeletonEntity.class);

        // the cells
        if (i == 460) {
            D197.mob(c, 54, px + 6.5, py, pz - 7.5, 0.0F, D197.piece(0, 267, 0).e(20, 2).e(19, 1));
            D197.mob(c, 120, px + 9.5, py, pz - 7.5, 0.0F);
            D172.leaderZombie(c, px - 8.5, py, pz - 8.5, 0.0F);
            D197.mob(c, 120, px - 7.5, py, pz - 7.5, 0.0F, D197.piece(2, 307, 0).e(7, 3), D197.piece(4, 306, 0).e(7, 1));
        }
        if (i == 570) {
            killAll(c, net.minecraft.entity.living.mob.monster.ZombieEntity.class);
            killAll(c, net.minecraft.entity.living.mob.passive.VillagerEntity.class);
        }

        // two players and their wolves
        if (i == 575) {
            wolf1 = D172.make(c, 95, px + 1.5, py, pz + 1.5, 0.0F, 2, true).networkId;
            tame(c, wolf1, "probe");
            wolf2 = D172.make(c, 95, px + 3.5, py, pz - 1.5, 0.0F, 2, true).networkId;
            tame(c, wolf2, "probe2");
        }
        if (p2 != null && (i == 585 || i == 600 || i == 612)) interact(c, p2.networkId, 1);
        if (p2 != null && (i == 630 || i == 645)) interact2(c, p2, c.p.networkId);
        if (i == 660 || i == 672) {
            Entity w = entity(c, wolf2);
            if (w != null && !w.removed) interact(c, wolf2, 1);
        }
    }
}
