package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.entity.projectile.FireballEntity;
import net.minecraft.entity.projectile.ProjectileEntity;
import net.minecraft.entity.projectile.SmallFireballEntity;
import net.minecraft.entity.projectile.WitherSkullEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "fireball2" (B2, mutation campaign): the fireball and ghast paths the earlier scenarios never reached. One player (no second
 * one), a glass stage (a large fireball's explosion lights fires from its own unseeded Random: a golden cannot repeat that, so no opaque block below), difficulty normal,
 * mobGriefing off, pools of water and of lava one block above the floor (stationary liquid placed with flags 2).
 * <ul>
 * <li>6 a ghast floats in the water pool, 50 it is removed; 60 one floats in the lava pool, 110 removed (the flying mob's swimming and
 * lava movement); they shoot at the player (the large fireball's explosion over the stone floor).</li>
 * <li>100 to 150 fireballs with no shooter fly through a row of liquid: a large and a small one lava first and then water (the fire a
 * fireball catches in lava goes out in the water), then water first and then lava.</li>
 * <li>152 to 190 small fireballs fly into the wall in each direction (the fire goes to the air on the face that was hit).</li>
 * <li>240 to 250 (difficulty easy) wither skulls with no shooter hit a pig (no wither effect) and a falling block.</li>
 * <li>200 to 215 the sprinting player punches a large fireball into two pigs (the sprint's knockback: the fireball is pushed, the player
 * slows, the sprint ends); 230 he punches a small fireball: refused.</li>
 * </ul>
 * Records as "projhit" ({@code cproj}, {@code cmob}, {@code oent}, {@code mkill}, {@code health}, {@code wfill}, {@code hdiff},
 * {@code rule}, {@code itemrandom}); the player's packets are {@code clientpkt}.
 */
final class ScenarioFireball2 extends Scenario {
    int px, py, pz;
    int fb = -1;
    int ghastW = -1, ghastL = -1;

    boolean secondPlayer() {
        return false;
    }

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    int mob(Ctx c, int kind, double x, double y, double z) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("cmob i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + m.networkId);
        return m.networkId;
    }

    /** A ghast (or any mob kind {@code oent} knows) as the probes make it: {@code Entities.create}, facing 90, no initialization. */
    int ghast(Ctx c, double x, double y, double z) {
        Entity e = net.minecraft.entity.Entities.create(56, c.world);
        e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
        c.world.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:56 d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(0.0) + " d:" + hex(0.0) + " d:" + hex(0.0) + " i:0");
        return e.networkId;
    }

    /** A projectile with no shooter: kind 0 a ghast's large fireball (by hand), 1 a small one; flying with the acceleration, the velocity along x set. */
    int proj(Ctx c, int kind, double x, double y, double z, double ax, double ay, double az, double vx) {
        ProjectileEntity b;
        if (kind == 1) {
            b = new SmallFireballEntity(c.world, x, y, z, ax, ay, az);
        } else {
            // (the server's classes have no such constructor: ProjectileEntity(world, x, y, z, ax, ay, az) by hand)
            b = kind == 2 ? new WitherSkullEntity(c.world) : new FireballEntity(c.world);
            b.setPositionAndAngles(x, y, z, b.yaw, b.pitch);
            b.setPosition(x, y, z);
            double len = MathHelper.sqrt(ax * ax + ay * ay + az * az);
            b.accelerationX = ax / len * 0.1;
            b.accelerationY = ay / len * 0.1;
            b.accelerationZ = az / len * 0.1;
        }
        b.velocityX = vx;
        c.world.addEntity(b);
        c.lines.add("cproj i:" + c.i + " i:" + kind + " i:0 d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(ax) + " d:" + hex(ay) + " d:" + hex(az) + " d:" + hex(vx));
        return b.networkId;
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            c.world.getGameRules().set("mobGriefing", "false");
            c.lines.add("rule i:1 i:0");
            PotionUtil.pinItemRandom(c, 223);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            int r = 14;
            ScenarioPvp.fill(c, px - r, py, pz - r, px + r, py + 12, pz + r, 0);
            ScenarioPvp.fill(c, px - r, py - 8, pz - r, px + r, py - 1, pz + r, 20);
            ScenarioPvp.fill(c, px - r, py, pz - r, px + r, py + 12, pz - r, 20);
            ScenarioPvp.fill(c, px - r, py, pz + r, px + r, py + 12, pz + r, 20);
            ScenarioPvp.fill(c, px - r, py, pz - r, px - r, py + 12, pz + r, 20);
            ScenarioPvp.fill(c, px + r, py, pz - r, px + r, py + 12, pz + r, 20);
            // row A (z -1..1): lava x 4..6, water x 8..10 and 12..13; row B (z 3..5): water x 4..6, lava x 8..10; the ghasts' pools: water z -13..-9, lava z -7..-3 (x 3..7)
            ScenarioPvp.fill(c, px + 4, py - 3, pz - 1, px + 6, py, pz + 1, 11);
            ScenarioPvp.fill(c, px + 8, py - 3, pz - 1, px + 10, py, pz + 1, 9);
            ScenarioPvp.fill(c, px + 12, py - 3, pz - 1, px + 13, py, pz + 1, 9);
            ScenarioPvp.fill(c, px + 4, py - 3, pz + 3, px + 6, py, pz + 5, 9);
            ScenarioPvp.fill(c, px + 8, py - 3, pz + 3, px + 10, py, pz + 5, 11);
            ScenarioPvp.fill(c, px + 3, py - 3, pz - 13, px + 7, py, pz - 9, 9);
            ScenarioPvp.fill(c, px + 3, py - 3, pz - 7, px + 7, py, pz - 3, 11);
        }
        if (i >= 20 && i % 20 == 0 && c.p.invulnerableTimer < 18) PotionUtil.setHealth(c, 20.0F);

        // the ghasts in the liquids
        if (i == 6) ghastW = ghast(c, px + 5.5, py - 1.0, pz - 10.5);
        if (i == 50) {
            entity(c, ghastW).remove();
            c.lines.add("mkill i:" + i + " i:" + ghastW);
        }
        if (i == 60) ghastL = ghast(c, px + 5.5, py - 1.0, pz - 4.5);
        if (i == 110) {
            entity(c, ghastL).remove();
            c.lines.add("mkill i:" + i + " i:" + ghastL);
        }

        // fireballs through the rows of liquid, along x
        double yl = py + 0.1;
        if (i == 120) proj(c, 0, px + 2.0, yl, pz + 0.5, 1.0, 0.0, 0.0, 0.6);
        if (i == 128) proj(c, 1, px + 2.0, yl, pz + 0.5, 1.0, 0.0, 0.0, 0.6);
        if (i == 136) proj(c, 0, px + 2.0, yl, pz + 4.5, 1.0, 0.0, 0.0, 0.6);
        if (i == 144) proj(c, 1, px + 2.0, yl, pz + 4.5, 1.0, 0.0, 0.0, 0.6);
        // small fireballs into the wall: +z, -z, -x, down, up
        if (i == 152) proj(c, 1, px - 8.5, py + 0.8, pz - 12.0, 0.0, 0.0, 1.0, 0.0);
        if (i == 160) proj(c, 1, px - 8.5, py + 0.8, pz + 12.0, 0.0, 0.0, -1.0, 0.0);
        if (i == 168) proj(c, 1, px - 6.5, py + 0.8, pz - 8.5, -1.0, 0.0, 0.0, 0.0);
        if (i == 176) proj(c, 1, px - 8.5, py + 6.0, pz - 8.5, 0.0, -1.0, 0.0, 0.0);
        if (i == 184) proj(c, 1, px - 8.5, py + 1.0, pz - 8.5, 0.0, 1.0, 0.0, 0.0);
        // a large one along row A skimming the lava's edge (its box overlaps the lava by 0.15 only), through the second water as well
        if (i == 190) proj(c, 0, px + 2.0, yl, pz + 2.35, 1.0, 0.0, 0.0, 0.6);

        // the sprinting player punches a large fireball into two pigs, then a small one
        double y = py + 0.8;
        if (i == 199) PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, 30.0F, c.p.pitch, true));
        if (i == 200) selectSlot(c, 0);
        if (i == 201) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.action(c.p.networkId, 4));
        if (i == 202) {
            // (along his look vector at yaw 30: x - sin(30) * d, z + cos(30) * d)
            mob(c, 90, c.p.x - 3.0, py, c.p.z + 5.2);
            mob(c, 90, c.p.x - 5.0, py, c.p.z + 8.66);
        }
        if (i == 204) fb = proj(c, 0, c.p.x, y, c.p.z + 2.0, 0.0, 0.0, -1.0, 0.0);
        if (i == 205) interact(c, fb, 1);
        if (i == 230) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.action(c.p.networkId, 4));
        if (i == 232) fb = proj(c, 1, c.p.x, y, c.p.z + 2.0, 0.0, 0.0, -1.0, 0.0);
        if (i == 233) interact(c, fb, 1);

        // at difficulty easy a skull with no shooter hurts a pig without the wither effect; another hits a falling block (and a primed block's kind)
        if (i == 240) {
            c.world.difficulty = 1;
            c.lines.add("hdiff i:240 i:1");
        }
        if (i == 242) {
            mob(c, 90, c.p.x, py, c.p.z + 5.0);
            falling(c, c.p.x, py + 4.0, c.p.z + 9.0, 12);
        }
        if (i == 244) {
            proj(c, 2, c.p.x + 3.5, y, c.p.z + 5.0, -1.0, 0.0, 0.0, 0.0);
            proj(c, 2, c.p.x + 1.4, py + 4.2, c.p.z + 9.0, -1.0, 0.0, 0.0, 0.0);
        }
    }

    /** A falling block ({@code oent} kind 21, {@code extra} the block id). */
    void falling(Ctx c, double x, double y, double z, int id) {
        Entity e = new net.minecraft.entity.FallingBlockEntity(c.world, x, y, z, id);
        c.world.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:21 d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(0.0) + " d:" + hex(0.0) + " d:" + hex(0.0) + " i:" + id);
    }
}
