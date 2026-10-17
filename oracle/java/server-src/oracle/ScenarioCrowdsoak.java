package oracle;

import java.util.Random;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "crowdsoak" (B2, a mob farm in a pit, hard difficulty, night): a 25 x 25 stone pit (walls 5 high, open to the sky) round the
 * player, who wears iron armour with thorns (and Resistance IV; the health of both players is topped up every few ticks so nobody
 * dies) and swings an iron sword at the nearest monster within 5 blocks every 6 ticks. Every 80 ticks a wave of 4 seeded-random
 * hostile mobs (zombies, skeletons with their bows, creepers, spiders, cave spiders, now and then a witch) appears on the pit's floor
 * (made, initialized and added: the original's equipment rolls, jockeys and leader zombies are replayed); two wolves tamed by the
 * player, one tamed by the second player, an iron golem and two villagers fight on the other side. Primed TNT is dropped every 160
 * ticks and a TNT block chain (planks, bookshelves, glass round it) is lit at 300 and 620; creepers blow holes in the pit's wall and
 * furniture. 900 ticks; a second player joins at 40 and stands beside the first from 42.
 */
final class ScenarioCrowdsoak extends StageMode {
    Random rnd;

    int ticks() {
        return 900;
    }

    long seed() {
        return 1717L;
    }

    int difficulty() {
        return 3;
    }

    /** The hostile mob kinds of a wave. */
    int[] kinds() {
        return new int[]{54, 54, 51, 51, 50, 50, 52, 59};
    }

    int waveEvery() {
        return 80;
    }

    int waveSize() {
        return 4;
    }

    void second(Ctx c) throws Exception {
        net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 == null) return;
        int i = c.i;
        if (i == 41) {
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i >= 41) {
            // the second player's state before this tick (= after the last one), compared by the port's runner
            c.lines.add("p2dbg i:" + i + " d:" + D172.d(p2.x) + " d:" + D172.d(p2.y) + " d:" + D172.d(p2.z) + " d:" + D172.d(p2.velocityX) + " d:" + D172.d(p2.velocityY)
                    + " d:" + D172.d(p2.velocityZ) + " f:" + D172.f(p2.getHealth()) + " f:" + D172.f(p2.fallDistance) + " z:" + (p2.onGround ? 1 : 0));
        }
        if (i == 42) {
            p2.setPositionAndAngles(c.p.x + 2.5, c.p.y, c.p.z + 1.5, 90.0F, 0.0F);
            c.lines.add("p2at i:" + i + " d:" + D172.d(p2.x) + " d:" + D172.d(p2.y) + " d:" + D172.d(p2.z) + " f:" + D172.f(p2.yaw) + " f:" + D172.f(p2.pitch));
        }
        if (i >= 42) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
            if (i % 4 == 0) {
                p2.setHealth(20.0F);
                c.lines.add("p2health i:" + i + " f:" + D172.f(20.0F));
            }
        }
    }

    void wave(Ctx c, int n) {
        int[] kinds = kinds();
        for (int k = 0; k < n; k++) {
            int kind = kinds[rnd.nextInt(kinds.length)];
            if (c.i > 200 && rnd.nextInt(10) == 0) kind = 66;
            double a = rnd.nextDouble() * Math.PI * 2.0, r = 6.0 + rnd.nextDouble() * 5.0;
            double x = px + 0.5 + Math.cos(a) * r, z = pz + 0.5 + Math.sin(a) * r;
            D172.make(c, kind, x, py, z, 90.0F * rnd.nextInt(4), 0, true);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            rnd = new Random(seed());
            PotionUtil.pinItemRandom(c, 2017);
            D197.pinEnchantRandom(c, 20171L);
            c.world.difficulty = difficulty();
            c.lines.add("hdiff i:1 i:" + difficulty());
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 13, py - 3, pz - 13, px + 13, py - 1, pz + 13, 1, 0);
            D172.fill(c, px - 13, py, pz - 13, px + 13, py + 10, pz + 13, 0, 0);
            // the walls
            D172.fill(c, px - 13, py, pz - 13, px + 13, py + 4, pz - 13, 1, 0);
            D172.fill(c, px - 13, py, pz + 13, px + 13, py + 4, pz + 13, 1, 0);
            D172.fill(c, px - 13, py, pz - 13, px - 13, py + 4, pz + 13, 1, 0);
            D172.fill(c, px + 13, py, pz - 13, px + 13, py + 4, pz + 13, 1, 0);
            // furniture: a cobblestone / planks / glass wall east of the player, a bookshelf row and a glass pane in the west
            D172.fill(c, px + 7, py, pz - 4, px + 7, py + 2, pz + 4, 4, 0);
            D172.fill(c, px + 7, py + 1, pz - 1, px + 7, py + 1, pz + 1, 20, 0);
            D172.fill(c, px - 8, py, pz - 6, px - 8, py + 1, pz - 2, 47, 0);
            D172.fill(c, px - 8, py, pz + 2, px - 8, py + 2, pz + 6, 5, 0);
            // the TNT chain in the north east corner: TNT in a row between planks and bookshelves
            D172.fill(c, px + 3, py, pz + 9, px + 11, py, pz + 9, 46, 0);
            D172.fill(c, px + 3, py, pz + 8, px + 11, py + 1, pz + 8, 5, 0);
            D172.fill(c, px + 3, py, pz + 10, px + 11, py + 1, pz + 10, 47, 0);
            D172.fill(c, px + 3, py + 1, pz + 9, px + 11, py + 1, pz + 9, 5, 0);
            // a second, short chain in the south west
            D172.fill(c, px - 11, py, pz - 10, px - 8, py, pz - 10, 46, 0);
            D172.fill(c, px - 11, py + 1, pz - 10, px - 8, py + 1, pz - 10, 4, 0);
        }
        if (i == 3) {
            give(c, 0, 267, 1, 0);
            armor(c, 3, 306, 7, 2);
            armor(c, 2, 307, 7, 3, 0, 2);
            armor(c, 1, 308, 7, 1);
            armor(c, 0, 309, 7, 2, 2, 3);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 3));
            c.lines.add("effect i:3 i:11 i:100000 i:3");
        }
        if (i == 4) {
            // the friends: two wolves tamed by the player, one by the second player (its name is known at 40: tamed at 45), a golem, two villagers
            int w1 = D172.make(c, 95, px + 1.5, py, pz - 2.5, 0.0F, 2, true).networkId;
            int w2 = D172.make(c, 95, px - 1.5, py, pz - 2.5, 0.0F, 2, true).networkId;
            for (int w : new int[]{w1, w2}) {
                net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity wolf = (net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity) entity(c, w);
                wolf.setTamed(true);
                wolf.setOwnerName(c.p.getCommandSourceName());
                wolf.setHealth(20.0F);
                c.lines.add("wtame i:" + i + " i:" + w);
            }
            D172.make(c, 99, px - 6.5, py, pz - 6.5, 0.0F, 2, true);
            D172.make(c, 120, px - 7.5, py, pz - 5.5, 0.0F, 2, true);
            D172.make(c, 120, px - 5.5, py, pz - 7.5, 0.0F, 2, true);
        }
        second(c);
        if (i == 45) {
            int w3 = D172.make(c, 95, px + 3.5, py, pz - 0.5, 0.0F, 2, true).networkId;
            net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity wolf = (net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity) entity(c, w3);
            wolf.setTamed(true);
            wolf.setOwnerName("probe2");
            wolf.setHealth(20.0F);
            c.lines.add("wtame2 i:" + i + " i:" + w3 + " " + D197.hex("probe2"));
        }
        if (i == 10 || (i > 10 && (i - 10) % waveEvery() == 0 && i < ticks() - 150)) wave(c, i == 10 ? waveSize() + 3 : waveSize());
        // the player strikes the nearest monster in reach every 6 ticks
        if (i >= 20 && i % 6 == 0) D172.hitNearest(this, c, net.minecraft.entity.living.mob.monster.MonsterEntity.class, 5.0);
        if (i >= 20 && i % 5 == 0) PotionUtil.setHealth(c, 20.0F);
        // TNT: primed, dropped among the mobs every 160 ticks, and the two chains lit
        if (i >= 100 && i % 160 == 100) {
            double a = rnd.nextDouble() * Math.PI * 2.0, r = 5.0 + rnd.nextDouble() * 5.0;
            D197.tnt(c, px + 0.5 + Math.cos(a) * r, py + 0.5, pz + 0.5 + Math.sin(a) * r, 40 + rnd.nextInt(20));
        }
        if (i == 300) D197.tnt(c, px + 2.5, py, pz + 9.5, 30);
        if (i == 620) D197.tnt(c, px - 12.5, py, pz - 9.5, 25, true);
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
