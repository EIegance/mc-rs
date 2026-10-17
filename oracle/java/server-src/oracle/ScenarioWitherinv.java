package oracle;

import net.minecraft.entity.living.mob.monster.boss.WitherEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "witherinv" (B2, mutation campaign): the last ticks of a wither's 220 ticks of invulnerability. The player (creative, a
 * diamond sword) builds one T of soul sand with three wither skulls (as "witherbuild"'s A: the wither appears at 78), and hits the
 * wither on every tick from 285 to 315: the hits during the summoning are refused (the wither takes no damage while its counter
 * is above 0, not above 1), the first one after it lands (7 damage, then the hurt resistance window). The explosion at the end of the
 * summoning (power 7) wrecks the arena. Records as "witherbuild".
 */
final class ScenarioWitherinv extends WitherBase {
    boolean secondPlayer() {
        return false;
    }

    void sand(int t, int x, int z, boolean alongX) {
        click(t, x, py - 1, z, 1);
        click(t + 2, x, py, z, 1);
        if (alongX) {
            click(t + 4, x, py + 1, z, 5);
            click(t + 6, x, py + 1, z, 4);
        } else {
            click(t + 4, x, py + 1, z, 3);
            click(t + 6, x, py + 1, z, 2);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            difficulty(c, 2);
            PotionUtil.pinItemRandom(c, 223);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            arena(c);
            giveAt(2, 0, 88, 20, 0);
            giveAt(2, 1, 397, 20, 1);
            giveAt(2, 3, 276, 1, 0);
            select(8, 0);
            sand(10, px, pz + 3, true);
            select(68, 1);
            click(74, px, py + 1, pz + 3, 1);
            click(76, px - 1, py + 1, pz + 3, 1);
            click(78, px + 1, py + 1, pz + 3, 1);
            select(280, 3);
        }
        if (i == 3) gameMode(c, 1);
        runGives(c);
        if (i < 4) return;
        runPlan(c);
        WitherEntity w = wither(c, 0);
        if (i >= 285 && i <= 315 && w != null) interact(c, w.networkId, 1);
        if (i == 330) nbt(c, w, i - 1);
    }
}
