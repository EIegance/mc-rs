package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "statride" (A1 part 1, the statistics and achievements the server sends): a saddled pig and a carrot on a stick. The
 * player mounts a saddled pig standing on a stone slab over a shaft (a second slab five blocks lower, the shaft's floor eight
 * lower still). The first slab is removed: the pig falls exactly 5 blocks (the "flyPig" achievement needs more: none); the second
 * is removed: it falls 8 ("flyPig"). Then the player, holding a carrot on a stick with no uses left, rides the pig against the
 * shaft's walls until the pig's control goal wears the stick out by one use: the broken-item statistic of the carrot on a stick
 * (and the stick becoming a fishing rod).
 */
final class ScenarioStatride extends Scenario {
    int px, py, pz;
    int pig = -1;
    boolean answer;
    int answerAt = -1;

    void oent(Ctx c, int kind, double x, double y, double z) {
        Entity e = Dimmake.make(c.world, kind, x, y, z, 0.0, 0.0, 0.0, 0);
        c.world.addEntity(e);
        pig = e.networkId;
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + D157.d(x) + " d:" + D157.d(y) + " d:" + D157.d(z) + " d:" + D157.d(0.0) + " d:" + D157.d(0.0) + " d:" + D157.d(0.0) + " i:0");
    }

    void before(Ctx c) throws Exception {
        if (answer || c.i == answerAt) {
            // the client answers the server's teleport (the mount) with the player's position as the server has it
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            answer = false;
        } else {
            standStill(c);
        }
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 4, px + 6, py + 6, pz + 6, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 4, px + 6, py - 1, pz + 6, 1, 0);
            // the shaft: a stone block with a 3 x 3 hole from the floor's depth down; two slabs close it
            PotionUtil.fill(c, px - 1, py - 14, pz - 1, px + 3, py + 2, pz + 3, 1, 0);
            PotionUtil.fill(c, px, py - 13, pz, px + 2, py + 2, pz + 2, 0, 0);
            PotionUtil.fill(c, px, py - 6, pz, px + 2, py - 6, pz + 2, 1, 0);
            PotionUtil.fill(c, px, py - 1, pz, px + 2, py - 1, pz + 2, 1, 0);
        }
        if (i == 3) oent(c, 320, px + 1.5, py, pz + 1.5);
        if (i == 4) PotionUtil.give(c, 3, 398, 1, 25);
        if (i == 5) selectSlot(c, 3);
        // the mount
        if (i == 8) {
            interact(c, pig, 0);
            answer = true;
        }
        // the first slab (a fall of 5 blocks), the second (8 blocks)
        if (i == 24) PotionUtil.fill(c, px, py - 1, pz, px + 2, py - 1, pz + 2, 0, 0);
        if (i == 44) PotionUtil.fill(c, px, py - 6, pz, px + 2, py - 6, pz + 2, 0, 0);
        // the player gets off (sneak): the save data at the end holds no ridden entity
        if (i == 680) {
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.action(c.p.networkId, 1));
            answerAt = i + 2;
        }
    }
}
