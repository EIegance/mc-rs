package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.projectile.ArrowEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "np9thorns" (NP9): thorns damage to the shooter of an arrow that has left the world. As {@link ScenarioNpdmg}: the overworld, a
 * stone stage, the night, difficulty normal, the first player in an iron chestplate with thorns VII (the roll always succeeds), the
 * enchantment Random pinned.
 * <ul>
 * <li>72: a skeleton shoots an arrow (made by hand, {@code dispense}) at the player from 4 blocks away and is removed in the same tick
 *     (a despawn: {@code setDead}); the arrow hits the player two ticks later, and the player's thorns hurt the shooter that is no longer in
 *     the world ({@code attackEntityFrom} on the removed object: its hurt sound, its Random);</li>
 * <li>50: the same at a skeleton in thorns armour (a mob victim, out of the player's sight) 4 blocks away.</li>
 * </ul>
 * Records as {@link ScenarioNpdmg}'s: {@code nparrow}, {@code npkill}, {@code m197}, {@code armor}. 90 ticks.
 */
final class ScenarioNp9thorns extends WitherBase {
    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    /** An arrow made by hand and shot (shooter: the network id of the mob). */
    void arrow(Ctx c, double x, double y, double z, double dx, double dy, double dz, float force, float scale, int shooter) {
        ArrowEntity a = new ArrowEntity(c.world, x, y, z);
        a.dispense(dx, dy, dz, force, scale);
        a.shooter = entity(c, shooter);
        c.world.addEntity(a);
        c.lines.add("nparrow i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(dx) + " d:" + hex(dy) + " d:" + hex(dz)
                + " f:" + hexf(force) + " f:" + hexf(scale) + " i:" + shooter);
    }

    /** The mob shoots and is removed in the same tick. */
    void shootAndGo(Ctx c, int shooter, double x, double y, double z, double dx) {
        arrow(c, x, y, z, dx, 0.0, 0.0, 1.5F, 0.0F, shooter);
        entity(c, shooter).remove();
        c.lines.add("npkill i:" + c.i + " i:" + shooter);
    }

    int s1, s2, victim;

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 1) {
            difficulty(c, 2);
            c.world.getGameRules().set("mobGriefing", "false");
            c.lines.add("rule i:1 i:0");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
            D197.pinEnchantRandom(c, 2331L);
        }
        // the second player (joined at 40) 10 blocks south of the first
        if (i == 42) {
            net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
            p2.setPositionAndAngles(c.p.x, c.p.y, c.p.z + 10.0, 0.0F, 0.0F);
            c.lines.add("p2at i:42 d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z) + " f:" + hexf(p2.yaw) + " f:" + hexf(p2.pitch));
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 10, py, pz - 14, px + 40, py + 14, pz + 14, 0);
            fill(c, px - 10, py - 1, pz - 14, px + 40, py - 1, pz + 14, 1);
            put(c, px, py - 1, pz, 7, 0);
        }
        if (i == 3) armor(c, 2, 307, 7, 7);
        if (i == 70) s1 = D197.mob(c, 51, px + 4.5, py, pz + 0.5, 0.0F).networkId;
        if (i == 72) shootAndGo(c, s1, px + 4.5, py + 1.0, pz + 0.5, -1.0);
        if (i == 46) victim = D197.mob(c, 51, px + 26.5, py, pz + 0.5, 0.0F, D197.piece(3, 307, 0).e(7, 7)).networkId;
        if (i == 48) s2 = D197.mob(c, 51, px + 32.5, py, pz + 0.5, 0.0F).networkId;
        if (i == 50) shootAndGo(c, s2, px + 30.5, py + 1.0, pz + 0.5, -1.0);
        if (i >= 10 && i % 10 == 0 && c.p.invulnerableTimer < 18) PotionUtil.setHealth(c, 20.0F);
    }
}
