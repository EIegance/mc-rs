package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;

/**
 * Variant "np9end" (NP9): an iron golem in the End and the ender dragon. The {@link ScenarioEndenter} journey to the End (the player
 * stays on the platform, invulnerable); at 2 a stone floor in the void at (60..82, 59, 20..24), at 3 an iron golem on it at x 62.5. The
 * dragon implements {@code Monster}, so the golem's {@code ActiveTargetGoal} picks it once it is within 16 blocks and a path leads to
 * within 1.5 blocks of it: from 5 on the dragon is put 12 blocks east of the golem every tick ({@code dmove}; its wings, which throw
 * entities about, reach 6.5 blocks sideways of it), and the golem walks towards it. At 40 the dragon is put 3 blocks over the golem, wherever
 * it is: in the golem's tick (after the dragon's, which flings it) {@code IronGolemEntity.tryDamage} -> {@code
 * EnderDragonEntity.takeDamage(source, amount)} (the body, not a part) is {@code return false}: no damage, no knock-up. 120 ticks.
 */
final class ScenarioNp9end extends ScenarioEndenter {
    int golem = -1;

    EnderDragonEntity dragon(Ctx c) {
        for (Object o : c.server.worlds[2].entities) {
            if (o instanceof EnderDragonEntity) return (EnderDragonEntity) o;
        }
        return null;
    }

    void dmove(Ctx c, EnderDragonEntity d, double x, double y, double z, float yaw) {
        d.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.lines.add("dmove i:" + c.i + " i:" + d.networkId + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " f:" + f(0.0F));
    }

    void endTick(Ctx c, int since) throws Exception {
        EnderDragonEntity d = dragon(c);
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
        }
        if (since == 2) {
            for (int x = 60; x <= 82; x++) for (int z = 20; z <= 24; z++) xsetb(c, x, 59, z, 1, 0, 2);
        }
        if (since == 3) golem = xmob(c, 99, 62.5, 60.0, 22.5, 0.0F, false);
        if (d != null && !d.removed) {
            if (since >= 5 && since < 40) dmove(c, d, 74.5, 61.0, 22.5, -90.0F);
            if (since == 40) {
                Entity g = xentity(c, golem);
                dmove(c, d, g.x, g.y + 3.0, g.z, -90.0F);
            }
        }
    }
}
