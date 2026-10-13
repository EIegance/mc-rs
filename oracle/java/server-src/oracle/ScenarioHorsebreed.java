package oracle;

import net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "horsebreed" (D167): horse breeding. A walled stage with tame adult horses and donkeys of known attributes. The
 * player feeds two of them a golden carrot and a golden apple (they fall in love: hearts, the eating sound, health and
 * temper); they walk to each other and, after 60 ticks together, make a foal (the variant from either parent or at random,
 * the health, jump strength and speed from both and a random bonus). Three pairs in turn: two horses, a horse and a donkey
 * (a mule), two donkeys. The foals grow up in the 24000 ticks that follow (their size each tick). All saved at the end
 * ({@code entnbt}). Recorded: {@code give}, {@code wfill}, {@code mobat}, {@code horsemod}, {@code horsehash}.
 */
final class ScenarioHorsebreed extends Scenario {
    int px, py, pz;
    final int[] ids = new int[6];
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        D167.hashes(c, hashed);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 7, py, pz - 7, px + 7, py + 4, pz + 7, 0, 0);
            PotionUtil.fill(c, px - 7, py - 1, pz - 7, px + 7, py - 1, pz + 7, 1, 0);
            PotionUtil.fill(c, px - 6, py, pz - 6, px + 6, py + 2, pz - 6, 1, 0);
            PotionUtil.fill(c, px - 6, py, pz + 6, px + 6, py + 2, pz + 6, 1, 0);
            PotionUtil.fill(c, px - 6, py, pz - 5, px - 6, py + 2, pz + 5, 1, 0);
            PotionUtil.fill(c, px + 6, py, pz - 5, px + 6, py + 2, pz + 5, 1, 0);
            ids[0] = D167.horse(c, px + 2.5, py, pz + 0.5, 90.0F, 0, 0x0103, true, 30.0, 0.2, 0.6).networkId;
            ids[1] = D167.horse(c, px + 2.5, py, pz - 2.5, 90.0F, 0, 0x0206, true, 36.0, 0.25, 0.8).networkId;
            ids[2] = D167.horse(c, px - 3.5, py, pz + 2.5, 270.0F, 1, 0, true, 20.0, 0.175, 0.5).networkId;
            ids[3] = D167.horse(c, px - 3.5, py, pz - 1.5, 270.0F, 0, 0x0400, true, 28.0, 0.22, 0.7).networkId;
            ids[4] = D167.horse(c, px - 0.5, py, pz + 4.5, 180.0F, 1, 0, true, 24.0, 0.175, 0.5).networkId;
            ids[5] = D167.horse(c, px + 1.5, py, pz + 4.5, 180.0F, 1, 0, true, 18.0, 0.175, 0.5).networkId;
        }
        if (i == 4) {
            D167.give(c, 0, 396, 8);
            D167.give(c, 1, 322, 8);
            D167.give(c, 2, 296, 8);
        }
        // pair one
        if (i == 6) selectSlot(c, 0);
        if (i == 8) interact(c, ids[0], 0);
        if (i == 10) selectSlot(c, 1);
        if (i == 12) interact(c, ids[1], 0);
        // pair two: a horse and a donkey
        if (i == 150) selectSlot(c, 0);
        if (i == 152) interact(c, ids[3], 0);
        if (i == 154) selectSlot(c, 1);
        if (i == 156) interact(c, ids[2], 0);
        // pair three: two donkeys
        if (i == 290) selectSlot(c, 1);
        if (i == 292) interact(c, ids[4], 0);
        if (i == 294) selectSlot(c, 0);
        if (i == 296) interact(c, ids[5], 0);
        // a parent fed again while it is not an adult age 0 (the breeding age is 6000): only health and temper
        if (i == 340) selectSlot(c, 0);
        if (i == 342) interact(c, ids[0], 0);
        // a foal fed wheat (it grows)
        if (i == 380) selectSlot(c, 2);
        if (i == 382) {
            for (net.minecraft.entity.Entity e : D157.all(c, HorseBaseEntity.class)) {
                if (e.networkId > ids[5]) {
                    interact(c, e.networkId, 0);
                    break;
                }
            }
        }
        if (i == 399) D157.dumpNbt(c, 399, HorseBaseEntity.class);
    }
}
