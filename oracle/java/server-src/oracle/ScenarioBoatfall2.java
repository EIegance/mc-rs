package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.living.mob.passive.animal.AnimalEntity;
import net.minecraft.entity.vehicle.BoatEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "boatfall2" (T10a, NP4b): does the fall damage a boat passes to its rider reset the rider's love, as
 * {@code AnimalEntity.takeDamage} does ({@code inLoveTimer = 0})? Ten boats, each with a pig on top, are made at tick 3, 5
 * blocks above a stone floor in a row (the boat first, then the pig, which starts riding it). From tick 4 + k the pig k is fed
 * ({@code lovePlayer()}: 600 ticks, entity event 18), so the pigs are in different phases of their love timer when the boats land
 * (the love tick draws hearts only when the timer is a multiple of 10, from the pig's own Random: a reset that comes after the pig's
 * own tick of the landing is told apart by that one tick's draws, which show in the pig's ambient sounds and moves later).
 * Records: {@code bfl i:tick d:x d:y d:z} (a boat, then a pig that rides it) and {@code bflove i:tick i:networkId}.
 */
final class ScenarioBoatfall2 extends Scenario {
    static final int LANES = 10;
    int px, py, pz;
    final int[] pigs = new int[LANES];

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py - 1, pz - 16, px + 12, py - 1, pz + 16, 1, 0);
            PotionUtil.fill(c, px - 4, py, pz - 16, px + 12, py + 12, pz + 16, 0, 0);
            // bedrock under the player (the fake client never moves)
            PotionUtil.fill(c, px, py - 1, pz, px, py - 1, pz, 7, 0);
        }
        if (i == 3) {
            for (int k = 0; k < LANES; k++) {
                double x = px + 6.5, y = py + 5.0 + 0.3, z = pz - 12.0 + 2.5 * k + 0.5;
                BoatEntity boat = new BoatEntity(c.world, x, y, z);
                c.world.addEntity(boat);
                AnimalEntity pig = (AnimalEntity) Entities.create(90, c.world);
                pig.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
                c.world.addEntity(pig);
                pig.startRiding(boat);
                pigs[k] = pig.networkId;
                c.lines.add("bfl i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z));
            }
        }
        if (i >= 4 && i < 4 + LANES) {
            int k = i - 4;
            ((AnimalEntity) entity(c, pigs[k])).lovePlayer();
            c.lines.add("bflove i:" + i + " i:" + pigs[k]);
        }
    }
}
