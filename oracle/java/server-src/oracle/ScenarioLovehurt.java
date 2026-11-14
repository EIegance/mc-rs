package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "lovehurt" (parity read 2026-11-12, animals row 3): {@code AnimalEntity.takeDamage} ends the love mode (and clears the
 * walk target) for any damage, an attacker-less one too. Five pens (2 x 2 interior, a fence round: the line of sight to a cow stays open, the click on an entity reaches 6 blocks only with it), two cows in each, all fed wheat at
 * 6 to 15: N (control: the pair breeds), S (the first cow burns, {@code setOnFireFor(5)} at the placement), E (the first has
 * poison), W (a cactus is set into the first one's cell at 20 and taken out at 30), NE (a stone is set over the first one's head at
 * 20: suffocation, taken out at 26). A cow that was hurt must not breed; the second player joins at 40.
 * Recorded: {@code give}, {@code wfill}, {@code lhmob i:tick i:kind d:x d:y d:z f:yaw i:effect i:duration i:amplifier i:fireSeconds}.
 */
final class ScenarioLovehurt extends Scenario {
    int px, py, pz, cx, cz, wx, wz;
    int[] ids = new int[10];
    MobEntity[] cows = new MobEntity[10];
    // the pens' interior origins, relative to the player's block
    static final int[][] PENS = {{-1, -5}, {-1, 4}, {4, -1}, {-5, -1}, {2, -4}};

    void cow(Ctx c, int k, double x, double z, int effect, int fire) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(92, c.world);
        m.setPositionAndAngles(x, py, z, 90.0F * (k & 3), 0.0F);
        if (effect >= 0) m.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(effect, 400, 0));
        if (fire > 0) m.setOnFireFor(fire);
        c.world.addEntity(m);
        c.lines.add("lhmob i:" + c.i + " i:92 d:" + D157.d(x) + " d:" + D157.d(py) + " d:" + D157.d(z) + " f:" + D157.f(90.0F * (k & 3)) + " i:" + effect + " i:400 i:0 i:" + fire);
        cows[k] = m;
        ids[k] = m.networkId;
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 9, py, pz - 9, px + 9, py + 4, pz + 9, 0, 0);
            PotionUtil.fill(c, px - 9, py - 1, pz - 9, px + 9, py - 1, pz + 9, 1, 0);
            for (int[] p : PENS) {
                int x0 = px + p[0], z0 = pz + p[1];
                PotionUtil.fill(c, x0 - 1, py, z0 - 1, x0 + 2, py, z0 + 2, 85, 0);
                PotionUtil.fill(c, x0, py, z0, x0 + 1, py + 2, z0 + 1, 0, 0);
            }
            for (int k = 0; k < 5; k++) {
                int x0 = px + PENS[k][0], z0 = pz + PENS[k][1];
                cow(c, 2 * k, x0 + 0.5, z0 + 0.5, k == 2 ? 19 : -1, k == 1 ? 5 : 0);
                cow(c, 2 * k + 1, x0 + 1.5, z0 + 1.5, -1, 0);
            }
        }
        if (i == 4) D167.give(c, 0, 296, 64);
        if (i >= 6 && i <= 15) interact(c, ids[i - 6], 0);
        if (i == 20) {
            // a cactus into the west pen's first cow's cell, a stone over the north-east pen's first cow's head
            cx = MathHelper.floor(cows[6].x);
            cz = MathHelper.floor(cows[6].z);
            wx = MathHelper.floor(cows[8].x);
            wz = MathHelper.floor(cows[8].z);
            PotionUtil.fill(c, cx, py, cz, cx, py, cz, 81, 0);
            PotionUtil.fill(c, wx, py + 1, wz, wx, py + 1, wz, 1, 0);
        }
        if (i == 26) PotionUtil.fill(c, wx, py + 1, wz, wx, py + 1, wz, 0, 0);
        if (i == 30) PotionUtil.fill(c, cx, py, cz, cx, py, cz, 0, 0);
    }
}
