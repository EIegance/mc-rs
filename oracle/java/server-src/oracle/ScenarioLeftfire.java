package oracle;

import net.minecraft.entity.projectile.SmallFireballEntity;

/**
 * Variant "leftfire" (D22x): small fireballs with no shooter (what a dispenser launches: {@code new SmallFireballEntity(world,
 * x, y, z, dx, dy, dz)}), so {@code DamageSource.fireball(fireball, null)} has no attacker. At night (15000 at 1) a cow, a zombie, a
 * pig, a skeleton and a villager stand 10 blocks east of the first player in separate lanes (4); at 6 a fireball flies at each
 * from 7 blocks west of it ({@code cfire i:tick d:x d:y d:z d:dx d:dy d:dz}): the fire damage with no attacker, the
 * mob set on fire. 60 ticks.
 */
final class ScenarioLeftfire extends ScenarioLeft {
    static final int[] KINDS = {92, 54, 90, 51, 120};

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) level(c, 24);
        if (c.i == 4) {
            for (int k = 0; k < KINDS.length; k++) mob(c, KINDS[k], px + 10.5, py, pz + 4 * (k - 2) + 0.5);
        }
        if (c.i == 6) {
            for (int k = 0; k < KINDS.length; k++) {
                double x = px + 3.5, y = py + 0.8, z = pz + 4 * (k - 2) + 0.5;
                SmallFireballEntity f = new SmallFireballEntity(c.world, x, y, z, 1.0, 0.0, 0.0);
                c.world.addEntity(f);
                c.lines.add("cfire i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(1.0) + " d:" + hex(0.0) + " d:" + hex(0.0));
            }
        }
    }
}
