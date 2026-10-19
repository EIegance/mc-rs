package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.projectile.ArrowEntity;
import net.minecraft.entity.projectile.FireballEntity;
import net.minecraft.entity.projectile.ProjectileEntity;
import net.minecraft.entity.projectile.WitherSkullEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npdmg" (NP3, the damage matrix): the cases of the combat paths that stopped the port, in one run. The overworld, a
 * stone stage (air to 14 blocks above it), the night (15000), difficulty normal (hard from 120), mobGriefing off, a second player
 * 10 blocks south of the first (from 42). The first player ("probe") wears an iron chestplate with thorns VII (the roll always
 * succeeds, damage 1 + nextInt(4)); {@code Item.random} (208) and {@code EnchantmentHelper.RANDOM} (2331) are pinned; his health is set to 20 every 10 ticks when no blow was just
 * taken.
 * <ul>
 * <li>10: a skeleton in a stone column one block wide (its chestplate has thorns VII); 12: a wither (summoned whole: no
 * invulnerability) in a stone chamber;</li>
 * <li>30 and 55: an arrow with no shooter (a dispenser's) hits the wither from each side: {@code DamageSource.arrow(arrow, arrow)},
 * whose attacker is no living entity ({@code WitherEntity.takeDamage} refuses an undead living attacker only), the arrow its walk
 * target; 100: the wither is removed;</li>
 * <li>124 and 170: the player shoots an arrow straight up (made by hand: {@code dispense(0, 1, 0, force, 0)}, he is the shooter) and
 * it falls back on him after 5 ticks in the air: the arrow hurts its own shooter, whose thorns hurt the shooter again (himself);</li>
 * <li>210 and 250: an arrow the skeleton shot straight up hits it again: a mob in thorns armour hurt by its own arrow;</li>
 * <li>275: a ghast's large fireball with no shooter and a wither skull with no shooter, flying at each other 8 blocks up; the skull
 * hits the fireball ({@code DamageSource.MAGIC} 5: the fireball is marked damaged, false);</li>
 * <li>330: an ender crystal over an obsidian pad, 332 a lightning bolt on it: {@code Entity.struckByLightning} takes
 * {@code takeDamage(FIRE, 5)}, the crystal explodes.</li>
 * </ul>
 * Records: the stage's ({@code fill}, {@code put}, {@code armor}, {@code health}, {@code m197}, {@code wsummon}, {@code wbolt},
 * {@code wdiff}, {@code rule}, {@code wtime}) and {@code nparrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale i:shooter}
 * (shooter 0: none, -1: the player, else a network id), {@code npcrystal i:tick d:x d:y d:z f:yaw}, {@code npproj i:tick i:kind
 * i:shooter d:x d:y d:z d:ax d:ay d:az} (kind 0 a large fireball, 2 a wither skull; shooter 0), {@code npkill i:tick i:networkId}
 * ({@code Entity.remove()}). 380 ticks.
 */
final class ScenarioNpdmg extends WitherBase {
    int skeleton = -1, skeleton2 = -1, wither = -1, crystal = -1, fireball = -1;

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    /** An arrow made by hand and shot (shooter 0: nobody's, -1: the first player, else the mob with that network id). */
    void arrow(Ctx c, double x, double y, double z, double dx, double dy, double dz, float force, float scale, int shooter) {
        ArrowEntity a = new ArrowEntity(c.world, x, y, z);
        a.dispense(dx, dy, dz, force, scale);
        if (shooter == -1) a.shooter = c.p;
        else if (shooter > 0) a.shooter = entity(c, shooter);
        c.world.addEntity(a);
        c.lines.add("nparrow i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(dx) + " d:" + hex(dy) + " d:" + hex(dz)
                + " f:" + hexf(force) + " f:" + hexf(scale) + " i:" + shooter);
    }

    /** A projectile with no shooter ({@code new X(world, x, y, z, ax, ay, az)}, made by hand as the server has no such constructor). */
    void proj(Ctx c, int kind, double x, double y, double z, double ax, double ay, double az) {
        ProjectileEntity b = kind == 0 ? new FireballEntity(c.world) : new WitherSkullEntity(c.world);
        b.setPositionAndAngles(x, y, z, b.yaw, b.pitch);
        b.setPosition(x, y, z);
        double len = MathHelper.sqrt(ax * ax + ay * ay + az * az);
        b.accelerationX = ax / len * 0.1;
        b.accelerationY = ay / len * 0.1;
        b.accelerationZ = az / len * 0.1;
        c.world.addEntity(b);
        if (kind == 0) fireball = b.networkId;
        c.lines.add("npproj i:" + c.i + " i:" + kind + " i:0 d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(ax) + " d:" + hex(ay) + " d:" + hex(az));
    }

    void before(Ctx c) throws Exception {
        // both players stand still, Item.random is pinned (208), the second confirms its teleport at 41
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
        // the second player (joined at 40) 10 blocks south of the first: he hears the first one's thorns
        if (i == 42) {
            net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
            p2.setPositionAndAngles(c.p.x, c.p.y, c.p.z + 10.0, 0.0F, 0.0F);
            c.lines.add("p2at i:42 d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z) + " f:" + hexf(p2.yaw) + " f:" + hexf(p2.pitch));
        }
        // hard from 120: the thorns damage a player takes from himself (scaled with the difficulty for a mob, not for a player)
        if (i == 120) difficulty(c, 3);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 10, py, pz - 14, px + 32, py + 14, pz + 14, 0);
            fill(c, px - 10, py - 1, pz - 14, px + 32, py - 1, pz + 14, 1);
            // bedrock under the player (the fake client never moves)
            put(c, px, py - 1, pz, 7, 0);
            // the skeleton's column: 3 x 3 of stone, the middle column open to the sky
            fill(c, px + 7, py, pz - 1, px + 9, py + 3, pz + 1, 1);
            fill(c, px + 8, py, pz, px + 8, py + 4, pz, 0);
            // the wither's chamber: 7 x 7 of stone round 5 x 5 x 8 of air, a stone roof
            fill(c, px + 13, py, pz + 5, px + 19, py + 8, pz + 11, 1);
            fill(c, px + 14, py, pz + 6, px + 18, py + 7, pz + 10, 0);
            // the crystal's pad
            fill(c, px + 18, py - 1, pz - 13, px + 31, py - 1, pz + 1, 49);
        }
        if (i == 3) armor(c, 2, 307, 7, 7);
        if (i == 10) skeleton = D197.mob(c, 51, px + 8.5, py, pz + 0.5, 0.0F, D197.piece(3, 307, 0).e(7, 7)).networkId;
        if (i == 12) wither = summon(c, px + 16.5, py, pz + 8.5, 0.0F, false).networkId;
        // a dispenser's arrow at the wither, from the west and from the east (the wither is removed at 100: it wanders at 162, which the
        // port does otherwise - an open item, not part of this batch)
        if (i == 30 || i == 55) {
            Entity w = entity(c, wither);
            if (i == 30) arrow(c, w.x - 1.8, w.y + 2.0, w.z, 1.0, 0.0, 0.0, 1.5F, 0.0F, 0);
            else arrow(c, w.x + 1.8, w.y + 2.0, w.z, -1.0, 0.0, 0.0, 1.5F, 0.0F, 0);
        }
        // a second skeleton in the chamber shoots at the wither and is removed in the same tick: the arrow's attacker is a removed
        // skeleton, which is undead (the wither refuses it)
        if (i == 60) skeleton2 = D197.mob(c, 51, px + 14.5, py, pz + 8.5, 0.0F).networkId;
        if (i == 62) {
            Entity w = entity(c, wither);
            arrow(c, w.x - 1.8, w.y + 2.0, w.z, 1.0, 0.0, 0.0, 1.5F, 0.0F, skeleton2);
            entity(c, skeleton2).remove();
            c.lines.add("npkill i:62 i:" + skeleton2);
        }
        if (i == 100) {
            entity(c, wither).remove();
            c.lines.add("npkill i:100 i:" + wither);
        }
        // the player's arrow up
        if (i == 124) arrow(c, c.p.x, py + 1.5, c.p.z, 0.0, 1.0, 0.0, 0.5F, 0.0F, -1);
        if (i == 170) arrow(c, c.p.x, py + 1.5, c.p.z, 0.0, 1.0, 0.0, 0.8F, 0.0F, -1);
        // the skeleton's arrows up
        if (i == 210 || i == 250) {
            Entity s = entity(c, skeleton);
            if (s != null && !s.removed) arrow(c, s.x, py + 1.5, s.z, 0.0, 1.0, 0.0, i == 210 ? 0.6F : 1.0F, 0.0F, skeleton);
        }
        // a skull and a fireball with no shooter fly at each other
        if (i == 275) {
            proj(c, 0, px - 8.5, py + 8, pz - 8.5, 1.0, 0.0, 0.0);
            proj(c, 2, px - 4.5, py + 8, pz - 8.5, -1.0, 0.0, 0.0);
        }
        // (the fireball flies on; it is removed before it hits anything: its explosion is flaming, and the fire it lights is drawn
        // from the explosion's own unseeded Random, which a golden cannot repeat)
        if (i == 290) {
            entity(c, fireball).remove();
            c.lines.add("npkill i:290 i:" + fireball);
        }
        // the crystal and the bolt
        if (i == 330) {
            Entity e = net.minecraft.entity.Entities.create(200, c.world);
            e.setPositionAndAngles(px + 24.5, py, pz - 6.5, 0.0F, 0.0F);
            c.world.addEntity(e);
            crystal = e.networkId;
            c.lines.add("npcrystal i:" + i + " d:" + hex(px + 24.5) + " d:" + hex(py) + " d:" + hex(pz - 6.5) + " f:" + hexf(0.0F));
        }
        if (i == 332) {
            Entity e = entity(c, crystal);
            c.world.addGlobalEntity(new net.minecraft.entity.global.LightningBoltEntity(c.world, e.x, e.y, e.z));
            c.lines.add("wbolt i:" + i + " d:" + hex(e.x) + " d:" + hex(e.y) + " d:" + hex(e.z));
        }
        // the player's health, now and then (not right after a blow)
        if (i >= 10 && i % 10 == 0 && c.p.invulnerableTimer < 18) PotionUtil.setHealth(c, 20.0F);
    }
}
