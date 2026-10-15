package oracle;

import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;
import net.minecraft.entity.projectile.FireballEntity;
import net.minecraft.entity.projectile.ProjectileEntity;
import net.minecraft.entity.projectile.SmallFireballEntity;
import net.minecraft.entity.projectile.WitherSkullEntity;

/**
 * Variant "dragonskull" (D238): fireballs and wither skulls against the parts of the ender dragon. The {@link ScenarioEndenter}
 * journey to the End; the player is made invulnerable ({@code invul}). The dragon (health 100: {@code dhealth}) is put 40 blocks above
 * the platform at the second tick after the arrival and every 30 ticks ({@code dmove}); every 4 ticks from the 6th a projectile is
 * made 0.6 blocks above the top of one of its seven parts in turn, accelerating straight down ({@code xproj i:tick i:kind
 * i:shooter d:x d:y d:z d:ax d:ay d:az}; kind 0 a ghast's {@code FireballEntity}, 1 a {@code SmallFireballEntity}, 2 a {@code
 * WitherSkullEntity}, 3 a charged one), shot in turn by the player (shooter 1: {@code new X(world, player, ax, ay, az)}, then its
 * place set), by a chicken standing on the platform (2: a mob; the stand-in for the wither / ghast / blaze that shoots them) and by
 * nobody (0: a dispenser's small fireball {@code new SmallFireballEntity(world, x, y, z, ax, ay, az)}; the server's jar has no such
 * constructor of the others). {@code ProjectileEntity.tick} finds the part
 * as an entity of its search; {@code onHit} makes {@code part.takeDamage(source, amount)} reach {@code EnderDragonEntity.takeDamage(
 * part, source, amount)}: the dragon turns and only a source whose attacker is a player goes on to hurt it; the fireballs and the
 * skulls explode there (the explosion hurts the parts in their own right). 200 ticks.
 */
final class ScenarioDragonskull extends ScenarioEndenter {
    int shot = 0;
    int mobNid = -1;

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
        if (since == 1) mobNid = xmob(c, 93, 100.5, 50.0, -3.5, 0.0F, false);
        if (since == 2) {
            d.setHealth(100.0F);
            c.lines.add("dhealth i:" + c.i + " i:" + d.networkId + " f:" + f(100.0F));
        }
        if (since == 2 || since % 30 == 0) {
            double x = 97.5 + (since % 7), y = 90.5, z = 3.5 + (since % 5);
            float yaw = 210.0F + since;
            d.setPositionAndAngles(x, y, z, yaw, 0.0F);
            c.lines.add("dmove i:" + c.i + " i:" + d.networkId + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " f:" + f(0.0F));
        }
        if (since >= 6 && since <= 120 && since % 4 == 2) {
            net.minecraft.entity.Entity part = d.parts[shot % d.parts.length];
            double x = part.x, y = part.shape.maxY + 0.6, z = part.z;
            int kind = shot % 4;
            // (the server's jar has no shooterless constructor of the ghast's fireball or the skull: only a dispenser's small fireball)
            int shooter = (shot / 4) % 3;
            if (shooter == 0 && kind != 1) shooter = 2;
            net.minecraft.world.World xw = c.server.worlds[2];
            net.minecraft.entity.living.LivingEntity who = shooter == 1 ? c.p : shooter == 2 ? (net.minecraft.entity.living.LivingEntity) xentity(c, mobNid) : null;
            if (shooter == 2 && (who == null || who.removed)) {
                // (the chicken that shoots is gone: the player does)
                shooter = 1;
                who = c.p;
            }
            ProjectileEntity p;
            if (kind == 0) {
                p = new FireballEntity(xw, who, 0.0, -1.0, 0.0);
            } else if (kind == 1) {
                p = shooter != 0 ? new SmallFireballEntity(xw, who, 0.0, -1.0, 0.0) : new SmallFireballEntity(xw, x, y, z, 0.0, -1.0, 0.0);
            } else {
                WitherSkullEntity w = new WitherSkullEntity(xw, who, 0.0, -1.0, 0.0);
                if (kind == 3) w.setCharged(true);
                p = w;
            }
            if (shooter != 0) {
                // (as WitherEntity.shootSkullAt leaves it: the fields, not the box)
                p.y = y;
                p.x = x;
                p.z = z;
            }
            xw.addEntity(p);
            c.lines.add("xproj i:" + c.i + " i:" + kind + " i:" + shooter + " i:" + (who == null ? 0 : who.networkId) + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0));
            shot++;
        }
    }
}
