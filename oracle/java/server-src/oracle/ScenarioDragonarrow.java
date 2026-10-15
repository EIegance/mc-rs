package oracle;

import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;

/**
 * Variant "dragonarrow" (D224): arrows against the parts of the ender dragon. The {@link ScenarioEndenter} journey to the End; the
 * player is made invulnerable ({@code invul}). The dragon (health 100: {@code dhealth}) is put next to the platform at the second
 * tick after the arrival and every 30 ticks ({@code dmove}); every 4 ticks from the 6th an arrow is dropped from 1.2 blocks above the
 * top of one of its seven parts in turn ({@code xarrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale i:shooter}), shot by the
 * player (1) in turn with a dispenser (0, no shooter): {@code EnderDragonPart.takeDamage} reaches {@code EnderDragonEntity.takeDamage(
 * part, source, amount)}, which turns the dragon and lets only a player's arrow through to {@code damageDragon} (a part but the head
 * takes a quarter of the damage plus one); the part is no living entity (no stuck arrow), the arrow is removed. 200 ticks.
 */
final class ScenarioDragonarrow extends ScenarioEndenter {
    int shot = 0;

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
        if (since == 2) {
            d.setHealth(100.0F);
            c.lines.add("dhealth i:" + c.i + " i:" + d.networkId + " f:" + f(100.0F));
        }
        if (since == 2 || since % 30 == 0) {
            double x = 97.5 + (since % 7), y = 50.5, z = 3.5 + (since % 5);
            float yaw = 210.0F + since;
            d.setPositionAndAngles(x, y, z, yaw, 0.0F);
            c.lines.add("dmove i:" + c.i + " i:" + d.networkId + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " f:" + f(0.0F));
        }
        if (since >= 6 && since <= 120 && since % 4 == 2) {
            net.minecraft.entity.Entity part = d.parts[shot % d.parts.length];
            double x = part.x, y = part.shape.maxY + 1.2, z = part.z;
            int shooter = shot % 2 == 0 ? 1 : 0;
            net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.server.worlds[2], x, y, z);
            a.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
            if (shooter == 1) a.shooter = c.p;
            c.server.worlds[2].addEntity(a);
            c.lines.add("xarrow i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0) + " f:" + f(1.5F) + " f:" + f(1.0F) + " i:" + shooter);
            shot++;
        }
    }
}
