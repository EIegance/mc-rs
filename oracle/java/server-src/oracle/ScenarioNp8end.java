package oracle;

import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;

/**
 * Variant "np8end" (NP8, batch B6): three arms of the ender dragon's parts that were left unported. The {@link ScenarioEndenter} journey to the
 * End; the player is made invulnerable ({@code invul}) and given a saddle ({@code held}).
 * <ol>
 * <li>Saddle (ticks 2 to 38 after the arrival): the dragon is put next to the platform ({@code dmove}) and the client hits whichever of its
 *     parts is within reach with the saddle in its hand ({@code SaddleItem.attack}: {@code interact(stack, null, dragon)} is false for a
 *     non-pig, the attack still counts as the item used).</li>
 * <li>Lava (40 to 108): a cube of lava sources (x 112..119, y 40..47, z -4..3) is made in the End, and from the 42nd tick the dragon is put
 *     into it every 14 ticks at another place. A part whose box (shrunk by 0.1, 0.4, 0.1) meets lava takes {@code DamageSource.LAVA} for 4
 *     (the dragon turns) and burns for 15 s (its fire then hurts it every 20 ticks); the head and the body also destroy the lava, which flows back.</li>
 * <li>Void (110 on): the dragon is put at y -100 and later at y -66 (its parts straddle y -64): {@code Entity.baseTick} -> {@code voidTick} ->
 *     {@code remove()} of each part below y -64.</li>
 * </ol>
 * 200 ticks.
 */
final class ScenarioNp8end extends ScenarioEndenter {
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
            held(c, 0, 329, 1, 0);
        }
        if (since == 40) {
            for (int x = 112; x <= 119; x++) for (int y = 40; y <= 47; y++) for (int z = -4; z <= 3; z++) xsetb(c, x, y, z, 11, 0, 2);
        }
        if (d == null || d.removed) return;
        // the saddle
        if (since >= 2 && since <= 38) {
            if (since == 2 || since == 32) dmove(c, d, 97.5 + (since % 7), 50.5, 3.5 + (since % 5), 210.0F + since);
            if (since >= 3 && since % 2 == 1) {
                for (net.minecraft.entity.Entity part : d.parts) {
                    double dx = part.x - c.p.x, dy = part.y - c.p.y, dz = part.z - c.p.z;
                    if (dx * dx + dy * dy + dz * dz < 30.0) {
                        interact(c, part.networkId, 1);
                        break;
                    }
                }
            }
        }
        // the lava
        if (since >= 42 && since <= 106 && (since - 42) % 14 == 0) {
            int k = (since - 42) / 14;
            dmove(c, d, 114.5 + (k * 3) % 4, 39.5 + (k * 2) % 4, -2.5 + (k * 5) % 4, 20.0F + 70.0F * k);
        }
        // the void
        if (since == 110) dmove(c, d, 100.5, -100.0, 0.5, 90.0F);
        if (since == 150) dmove(c, d, 60.5, -66.0, 30.5, 0.0F);
        if (since == 170) dmove(c, d, 60.5, -62.0, 30.5, 135.0F);
    }
}
