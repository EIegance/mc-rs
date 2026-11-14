package oracle;

import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;

/**
 * Variant "dragontnt": blasts with a living source against the parts of the ender dragon (`EnderDragonEntity.takeDamage(part,
 * source, amount)` -> `damageDragon(source)`: the explosion's attacker, `Explosion.getSource()`, reaches `LivingEntity.takeDamage`:
 * the knockback away from it, the revenge target, the player that gets the credit). The {@link ScenarioEndenter} journey to the
 * End; the player is made invulnerable ({@code invul}). The dragon is put 40 blocks above the platform at the second tick after
 * the arrival and every 30 ticks ({@code dmove}); its health is set to 100 every 6 ticks ({@code dhealth}). Every 6 ticks from the
 * 6th a blast is made five blocks beside and two above one of its seven parts in turn ({@code xblast i:tick i:mode i:chickenNid d:x
 * d:y d:z}), in turn: 0 {@code explode(chicken, .., 2.0F)} (the chicken on the platform is a {@code LivingEntity}), 1 a primed TNT (fuse 4) lit by the player, 2 one lit by the chicken, 3 one with no igniter. 200 ticks.
 */
final class ScenarioDragontnt extends ScenarioEndenter {
    int shot = 0;
    int chickenNid = -1;

    EnderDragonEntity dragon(Ctx c) {
        for (Object o : c.server.worlds[2].entities) {
            if (o instanceof EnderDragonEntity) return (EnderDragonEntity) o;
        }
        return null;
    }

    void endTick(Ctx c, int since) throws Exception {
        EnderDragonEntity d = dragon(c);
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
        }
        if (d == null || d.removed) return;
        if (since == 1) chickenNid = xmob(c, 93, 100.5, 50.0, -3.5, 0.0F, false);
        if (since == 2 || since % 30 == 0) {
            double x = 97.5 + (since % 7), y = 90.5, z = 3.5 + (since % 5);
            float yaw = 210.0F + since;
            d.setPositionAndAngles(x, y, z, yaw, 0.0F);
            c.lines.add("dmove i:" + c.i + " i:" + d.networkId + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " f:" + f(0.0F));
        }
        if (since == 2 || since % 6 == 0) {
            d.setHealth(100.0F);
            c.lines.add("dhealth i:" + c.i + " i:" + d.networkId + " f:" + f(100.0F));
        }
        if (since >= 6 && since <= 120 && since % 6 == 0) {
            net.minecraft.entity.Entity part = d.parts[shot % d.parts.length];
            double x = part.x + 5.0, y = part.y + 2.0, z = part.z;
            int mode = shot % 4;
            net.minecraft.world.World xw = c.server.worlds[2];
            net.minecraft.entity.living.LivingEntity chicken = (net.minecraft.entity.living.LivingEntity) xentity(c, chickenNid);
            if (chicken == null || chicken.removed) {
                chicken = null;
            }
            // (a chicken that is gone credits nothing: the blast of the unlit TNT stands in)
            if (chicken == null && (mode == 0 || mode == 2)) mode = 3;
            if (mode == 0) {
                xw.explode(chicken, x, y, z, 2.0F, false, true);
            } else {
                net.minecraft.entity.living.LivingEntity ig = mode == 1 ? c.p : mode == 2 ? chicken : null;
                net.minecraft.entity.PrimedTntEntity t = new net.minecraft.entity.PrimedTntEntity(xw, x, y, z, ig);
                t.fuseTimer = 4;
                xw.addEntity(t);
            }
            c.lines.add("xblast i:" + c.i + " i:" + mode + " i:" + chickenNid + " d:" + d(x) + " d:" + d(y) + " d:" + d(z));
            shot++;
        }
    }
}
