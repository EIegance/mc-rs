package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "statbreak" (A1 part 1, the statistics and achievements the server sends): items that break on their next wear, by
 * every route the survival player has: a wooden sword hitting a pig (the sword: wear 1, the used-item statistic after the break
 * statistic is not sent for a hit that ... see the golden), a stone axe hitting a cow (a tool wears 2 per hit), shears on a sheep,
 * a wooden hoe hitting a pig (a hoe does not count as used), a golden shovel hitting a pig, flint and steel on a block of TNT
 * (the block's use: the broken-item statistic only), a fishing rod cast onto the floor and reeled in (wear 2 in the ground), and
 * a bow shot (the arrow, then the bow breaks). Every stack is given with its last use.
 */
final class ScenarioStatbreak extends Scenario {
    int px, py, pz;
    int pigA, pigB, cow, sheep;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 95L);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 4, px + 12, py + 6, pz + 8, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 4, px + 12, py - 1, pz + 8, 1, 0);
            // a stone ring around the animals' pen: the player at (px, pz), the pen one block wide around the spots
            PotionUtil.fill(c, px - 3, py, pz - 3, px + 3, py + 2, pz - 3, 1, 0);
            PotionUtil.fill(c, px - 3, py, pz + 3, px + 3, py + 2, pz + 3, 1, 0);
            PotionUtil.fill(c, px - 3, py, pz - 3, px - 3, py + 2, pz + 3, 1, 0);
            PotionUtil.fill(c, px + 3, py, pz - 3, px + 3, py + 2, pz + 3, 1, 0);
        }
        if (i == 3) {
            pigA = D157.place(c, 90, px + 1.5, py, pz + 0.5, 90.0F).networkId;
            pigB = D157.place(c, 90, px + 0.5, py, pz + 1.5, 0.0F).networkId;
            cow = D157.place(c, 92, px - 0.9, py, pz + 0.5, 270.0F).networkId;
            sheep = D157.place(c, 91, px + 0.5, py, pz - 0.9, 180.0F).networkId;
        }
        // a wooden sword with no uses left on a pig
        if (i == 4) PotionUtil.give(c, 0, 268, 1, 59);
        if (i == 5) interact(c, pigA, 1);
        // a stone axe on the cow
        if (i == 8) PotionUtil.give(c, 0, 275, 1, 131);
        if (i == 9) interact(c, cow, 1);
        // shears on the sheep
        if (i == 12) PotionUtil.give(c, 0, 359, 1, 238);
        if (i == 13) interact(c, sheep, 0);
        // a wooden hoe on the second pig (no used-item statistic, no wear), a golden shovel (wear 2: it breaks)
        if (i == 16) PotionUtil.give(c, 0, 290, 1, 59);
        if (i == 17) interact(c, pigB, 1);
        if (i == 20) PotionUtil.give(c, 0, 284, 1, 32);
        if (i == 21) interact(c, pigB, 1);
        // a fishing rod with one use left: cast onto the floor, reeled in once the bobber lies in the ground
        if (i == 60) {
            PotionUtil.give(c, 0, 346, 1, 63);
            ScenarioBow.look(c, 90.0F, 30.0F);
        }
        if (i == 62) PotionUtil.use(c, 346, 1, 63);
        if (i == 100) PotionUtil.use(c, 346, 1, 63);
        // a bow with one use left, one arrow: the shot, then the bow is gone
        if (i == 110) {
            ScenarioBow.look(c, 90.0F, -10.0F);
            PotionUtil.give(c, 0, 261, 1, 384);
            PotionUtil.give(c, 1, 262, 1, 0);
        }
        if (i == 112) ScenarioBow.useBow(c);
        if (i == 134) ScenarioBow.release(c);
        // flint and steel on TNT (last: the explosion kills the player, whose TNT it is, and the animals around)
        if (i == 140) {
            PotionUtil.fill(c, px + 2, py, pz + 2, px + 2, py, pz + 2, 46, 0);
            PotionUtil.give(c, 0, 259, 1, 64);
        }
        if (i == 142) {
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + 2, py, pz + 2, 1, 259, 1, 64, 0.5F, 1.0F, 0.5F));
        }
    }
}
