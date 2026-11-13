package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.entity.vehicle.BoatEntity;

/**
 * Variant "fallorder" (parity read audit, suspect 4): {@code Entity.move} runs {@code checkFallDamage} (-> {@code takeFallDamage}) before
 * {@code checkBlockCollisions}. (a) A TNT minecart falls 5 blocks off-rail onto a wooden pressure plate (tick 5; at 3 the plate): it
 * explodes in its fall damage, before the plate under it is touched, so the plate never clicks. (b) A boat with a pig falls 5 blocks onto
 * a wooden plate (tick 62; the stage is rebuilt at 58, after the blast): the pig is hurt by the fall, then the boat presses the plate.
 * Records are the minecart's ({@code cart}) and the boat-fall scenario's ({@code fallboat}). The blocks of the box and every entity's
 * state are compared every tick ({@link EdgeBase}).
 */
final class ScenarioFallorder extends EdgeBase {
    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) stage(c);
        if (i == 3) cartPut(c, px + 7, py, pz, 72, 0, 3);
        if (i == 5) cart(c, 3, px + 7.5, py + 5.0, pz + 0.5);
        if (i == 58) {
            // the area of the second lane rebuilt after the blast (the stage's fill records replay at tick 2 only)
            for (int x = px + 4; x <= px + 8; x++) {
                for (int z = pz + 4; z <= pz + 9; z++) {
                    cartPut(c, x, py - 1, z, 1, 0, 3);
                    for (int y = py; y <= py + 6; y++) cartPut(c, x, y, z, 0, 0, 3);
                }
            }
        }
        if (i == 59) cartPut(c, px + 6, py, pz + 7, 72, 0, 3);
        if (i == 62) {
            double x = px + 6.5, y = py + 5.0 + 0.3, z = pz + 7.5;
            BoatEntity boat = new BoatEntity(c.world, x, y, z);
            c.world.addEntity(boat);
            MobEntity m = (MobEntity) Entities.create(90, c.world);
            m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
            c.world.addEntity(m);
            m.startRiding(boat);
            c.lines.add("fallboat i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:90");
        }
        runSched(c);
    }
}
