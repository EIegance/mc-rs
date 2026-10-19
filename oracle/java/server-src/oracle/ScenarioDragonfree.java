package oracle;

import net.minecraft.entity.EnderCrystalEntity;
import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;

/**
 * Variant "dragonfree" (T6, N8): the ender dragon flying free. The {@link ScenarioEndenter} journey to the End; the player is made
 * invulnerable ({@code invul}) and given a diamond sword ({@code held}); nothing moves the dragon ({@code dmove}: the other
 * dragon scenarios put it next to the platform every 30 ticks) and its health is lowered once (150: {@code dhealth}) so the
 * crystals' heal beam has something to heal. The crystals on the pillars heal it; from 1900 ticks after the arrival one
 * crystal (the 3 x n-th of those alive) is shot every 70 ticks by an arrow made above it ({@code hbarrow i:tick d:x d:y d:z i:shooter i:fire}, as in
 * ScenarioDragonhits): it explodes, the dragon (target a destroyed crystal) takes the damage of its death and the pillar breaks.
 * Whenever a part of the dragon is within reach of the player on an even tick the player hits it (the sword). Per tick: the
 * End's entities, the dragon's fields and its seven parts ({@code xdragon}), the packets. 3000 ticks.
 */
final class ScenarioDragonfree extends ScenarioEndenter {
    int shot = 0;

    EnderDragonEntity dragon(Ctx c) {
        for (Object o : c.server.worlds[2].entities) {
            if (o instanceof EnderDragonEntity) return (EnderDragonEntity) o;
        }
        return null;
    }

    void endTick(Ctx c, int since) throws Exception {
        EnderDragonEntity d = dragon(c);
        net.minecraft.world.World xw = c.server.worlds[2];
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
            held(c, 0, 276, 1, 0);
        }
        if (d != null && !d.removed) {
            if (since == 2) {
                d.setHealth(150.0F);
                c.lines.add("dhealth i:" + c.i + " i:" + d.networkId + " f:" + f(150.0F));
            }
            if (since >= 3 && since % 2 == 0 && d.getHealth() > 0.0F) {
                for (net.minecraft.entity.Entity part : d.parts) {
                    double dx = part.x - c.p.x, dy = part.y - c.p.y, dz = part.z - c.p.z;
                    if (dx * dx + dy * dy + dz * dz < 30.0) {
                        interact(c, part.networkId, 1);
                        break;
                    }
                }
            }
        }
        if (since >= 1900 && (since - 1900) % 70 == 0 && shot < 13) {
            int alive = 0;
            for (Object o : xw.entities) {
                if (o instanceof EnderCrystalEntity && !((EnderCrystalEntity) o).removed) alive++;
            }
            int k = 0;
            for (Object o : xw.entities) {
                if (!(o instanceof EnderCrystalEntity) || ((EnderCrystalEntity) o).removed) continue;
                if (k++ != (shot * 3) % Math.max(alive, 1)) continue;
                EnderCrystalEntity cr = (EnderCrystalEntity) o;
                double x = cr.x, y = cr.y + 3.2, z = cr.z;
                net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(xw, x, y, z);
                a.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
                a.shooter = c.p;
                xw.addEntity(a);
                c.lines.add("hbarrow i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:1 i:0");
                break;
            }
            shot++;
        }
    }
}
