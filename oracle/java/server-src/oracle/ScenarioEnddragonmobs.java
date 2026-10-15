package oracle;

import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;

/**
 * Variant "enddragonmobs" (D22x): the ender dragon hurting mobs. The {@link ScenarioEndenter} journey to the End; the player
 * is made invulnerable ({@code invul}); at tick 2 after the arrival a dozen mobs (zombie, skeleton, creeper, farm animals, a
 * wolf, an enderman, a spider, a witch, a mooshroom) are made on the obsidian platform ({@code xmob}) and the dragon is put
 * on top of them ({@code dmove}) again every 8 ticks: {@code damageMobs} hurts every living entity within its head and body
 * boxes with {@code DamageSource.mob(dragon)} for 10.
 */
final class ScenarioEnddragonmobs extends ScenarioEndenter {
    EnderDragonEntity dragon(Ctx c) {
        for (Object o : c.server.worlds[2].entities) {
            if (o instanceof EnderDragonEntity) return (EnderDragonEntity) o;
        }
        return null;
    }

    void place(Ctx c, EnderDragonEntity d, double x, double y, double z, float yaw) {
        d.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.lines.add("dmove i:" + c.i + " i:" + d.networkId + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " f:" + f(0.0F));
    }

    void endTick(Ctx c, int since) throws Exception {
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
        }
        if (since == 2) {
            int[] kinds = {54, 51, 50, 90, 91, 92, 93, 95, 58, 52, 66, 96, 65};
            for (int k = 0; k < kinds.length; k++) {
                xmob(c, kinds[k], 98.5 + (k % 4) * 1.0, 50.0, -1.5 + (k / 4) * 1.5, 30.0F * k, false);
            }
        }
        EnderDragonEntity d = dragon(c);
        if (d != null && !d.removed && since >= 2 && (since == 2 || since % 8 == 0)) {
            place(c, d, 100.5, 50.5, 0.5, 210.0F + since);
        }
    }
}
