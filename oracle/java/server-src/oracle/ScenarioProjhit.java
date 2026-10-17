package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.entity.projectile.FireballEntity;
import net.minecraft.entity.projectile.WitherSkullEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "projhit" (Q24b): projectiles whose shooter is not what the port assumed. A glass stage (as "firelone"), difficulty normal
 * (hard from 100), mobGriefing off, a second player (joined at 40, put 10 blocks east at 42), a pig 5 blocks south of the first
 * player. Health of both players is reset to 20 every 20 ticks (when no blow was just taken).
 * <ul>
 * <li>70 a wither skull with no shooter (made by hand, the server has no such constructor; what a skull is after its chunk
 * was unloaded and loaded again) hits the first player: {@code DamageSource.MAGIC} 5, the wither effect (10 s on normal), the blast;
 * 90 one hits the pig; 110 one hits the player on hard (40 s); 130 one hits a second pig on hard.</li>
 * <li>150 a skull shot by a pig that is removed in the same tick: {@code ProjectileEntity.tick} removes a projectile whose shooter is
 * removed, so it never arrives.</li>
 * <li>175 to 201 a ghast's large fireball with no shooter, 2 blocks south of the first player, flying north at him, is punched by him
 * one tick later: the fireball flies south along his look vector with him as its shooter and hits a pig (6 damage as a player's
 * fireball: the player is the attacking player, the pig dies and drops experience).</li>
 * <li>235 to 250 a boat, a minecart and two bats; 237 a large fireball with no shooter each at the first three and a skull at the
 * fourth.</li>
 * <li>255 to 275 splash potions with no thrower on bats: poison, harming (1 block off) and healing.</li>
 * <li>272 to 300 the first player's snowball (thrown for real) and then his arrow (made by hand, he is its shooter) hit a ghast's
 * fireball with no shooter: it is deflected along his look vector into a pig; 300 an arrow with no shooter only marks one damaged ({@code bmarrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force
 * f:scale i:shooter}, {@code held i:tick i:slot i:id i:count i:damage}).</li>
 * <li>196 to 230 the same punched fireball hits the second player (put 7 blocks south): {@code DamageSource.fireball(fireball,
 * player)}, pvp; 215 a skull with no shooter hits the second player; 225 (health 3) a punched fireball kills the second player (the
 * death message names the first).</li>
 * </ul>
 * Records: {@code hdiff}, {@code rule}, {@code pvp}, {@code itemrandom}, {@code wfill}, {@code cmob i:tick i:kind d:x d:y d:z i:networkId},
 * {@code cproj i:tick i:kind i:shooterNetworkId d:x d:y d:z d:ax d:ay d:az} (kind 0 large fireball, 2 wither skull; shooter 0 none),
 * {@code oent} (as in "nethertransfer3": 41 boat, 42 minecart, 65 bat, 16 splash potion), {@code mkill}, {@code health}, {@code p2at}, {@code p2health}.
 */
final class ScenarioProjhit extends Scenario {
    int px, py, pz;
    int pigC = -1;
    int fb = -1;

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    int mob(Ctx c, int kind, double x, double y, double z) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("cmob i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + m.networkId);
        return m.networkId;
    }

    /** A projectile with no shooter ({@code new X(world, x, y, z, ax, ay, az)}; the large fireball by hand), or shot by a mob; returns its network id. */
    int proj(Ctx c, int kind, int shooterNid, double x, double y, double z, double ax, double ay, double az) {
        return proj(c, kind, shooterNid, x, y, z, ax, ay, az, 0.0);
    }

    /** As above with the velocity along x set (a shot that crosses the whole way in its first tick). */
    int proj(Ctx c, int kind, int shooterNid, double x, double y, double z, double ax, double ay, double az, double vx) {
        net.minecraft.entity.Entity f;
        if (shooterNid != 0) {
            LivingEntity who = (LivingEntity) entity(c, shooterNid);
            WitherSkullEntity w = new WitherSkullEntity(c.world, who, ax, ay, az);
            w.y = y;
            w.x = x;
            w.z = z;
            f = w;
        } else {
            // (the server's classes have no such constructors: ProjectileEntity(world, x, y, z, ax, ay, az) by hand)
            net.minecraft.entity.projectile.ProjectileEntity b = kind == 0 ? new FireballEntity(c.world) : new WitherSkullEntity(c.world);
            b.setPositionAndAngles(x, y, z, b.yaw, b.pitch);
            b.setPosition(x, y, z);
            double len = MathHelper.sqrt(ax * ax + ay * ay + az * az);
            b.accelerationX = ax / len * 0.1;
            b.accelerationY = ay / len * 0.1;
            b.accelerationZ = az / len * 0.1;
            f = b;
        }
        f.velocityX = vx;
        c.world.addEntity(f);
        c.lines.add("cproj i:" + c.i + " i:" + kind + " i:" + shooterNid + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(ax) + " d:" + hex(ay) + " d:" + hex(az) + " d:" + hex(vx));
        return f.networkId;
    }

    /** {@code oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra}: 41 a boat, 42 a minecart, 65 a bat (facing 90). */
    void oent(Ctx c, int kind, double x, double y, double z) {
        oent(c, kind, x, y, z, 0);
    }

    void oent(Ctx c, int kind, double x, double y, double z, int extra) {
        Entity e;
        if (kind == 41) {
            e = new net.minecraft.entity.vehicle.BoatEntity(c.world, x, y, z);
        } else if (kind == 42) {
            e = new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, x, y, z);
        } else if (kind == 16) {
            e = new net.minecraft.entity.projectile.PotionEntity(c.world, x, y, z, new net.minecraft.item.ItemStack(373, 1, extra));
        } else {
            e = net.minecraft.entity.Entities.create(kind, c.world);
            e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
        }
        c.world.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(0.0) + " d:" + hex(0.0) + " d:" + hex(0.0) + " i:" + extra);
    }

    /** An arrow flying south from the first player's chest, shot by him ({@code shooter} 1) or by nobody (a dispenser's). */
    void arrow(Ctx c, int shooter) {
        net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, c.p.x, py + 1.5, c.p.z + 0.5);
        a.dispense(0.0, 0.0, 1.0, 1.5F, 0.0F);
        if (shooter == 1) a.shooter = c.p;
        c.world.addEntity(a);
        c.lines.add("bmarrow i:" + c.i + " d:" + hex(c.p.x) + " d:" + hex(py + 1.5) + " d:" + hex(c.p.z + 0.5) + " d:" + hex(0.0) + " d:" + hex(0.0) + " d:" + hex(1.0) + " f:" + hexf(1.5F) + " f:" + hexf(0.0F) + " i:" + shooter);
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
            ScenarioPvp.fill(c, px - r, py, pz - r, px - r + 2, py + 12, pz + r, 20);
        }
        if (i == 4) mob(c, 90, c.p.x, py, c.p.z + 5.0);

        PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 != null) {
            if (i == 41) {
                PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
            }
            if (i == 42 || i == 196) {
                if (i == 42) p2.setPositionAndAngles(c.p.x + 10.0, c.p.y, c.p.z, 90.0F, 0.0F);
                else p2.setPositionAndAngles(c.p.x, c.p.y, c.p.z + 7.0, 0.0F, 0.0F);
                c.lines.add("p2at i:" + i + " d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z) + " f:" + hexf(p2.yaw) + " f:" + hexf(p2.pitch));
            }
            if (i >= 42) {
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeBoolean(true);
                net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue2(c.conn2, c.lines, i, mv);
            }
            if (i >= 60 && i % 20 == 0 && i != 220 && p2.invulnerableTimer < 18) {
                p2.setHealth(20.0F);
                c.lines.add("p2health i:" + i + " f:" + hexf(20.0F));
            }
            if (i == 223) {
                p2.setHealth(3.0F);
                c.lines.add("p2health i:" + i + " f:" + hexf(3.0F));
            }
        }
        if (i >= 20 && i % 20 == 0 && c.p.invulnerableTimer < 18) PotionUtil.setHealth(c, 20.0F);

        double y = py + 0.8;
        // shooterless wither skulls, normal difficulty
        if (i == 70) proj(c, 2, 0, c.p.x + 3.5, y, c.p.z, -1.0, 0.0, 0.0);
        if (i == 90) proj(c, 2, 0, c.p.x + 3.5, y, c.p.z + 5.0, -1.0, 0.0, 0.0);
        if (i == 100) {
            c.world.difficulty = 3;
            c.lines.add("hdiff i:100 i:3");
        }
        // hard
        if (i == 110) proj(c, 2, 0, c.p.x + 3.5, y, c.p.z, -1.0, 0.0, 0.0);
        if (i == 125) mob(c, 90, c.p.x - 3.0, py, c.p.z + 5.0);
        if (i == 130) proj(c, 2, 0, c.p.x + 3.5, y, c.p.z + 5.0, -1.0, 0.0, 0.0);
        // a skull whose shooter is removed vanishes
        if (i == 150) {
            pigC = mob(c, 90, c.p.x + 4.5, py, c.p.z);
            proj(c, 2, pigC, c.p.x + 3.5, y, c.p.z, -100.0, 0.0, 0.0);
            Entity pig = entity(c, pigC);
            pig.remove();
            c.lines.add("mkill i:" + i + " i:" + pigC);
        }
        // the first player punches a fireball into a pig
        if (i == 175) mob(c, 90, c.p.x, py, c.p.z + 5.0);
        if (i == 180) fb = proj(c, 0, 0, c.p.x, y, c.p.z + 2.0, 0.0, 0.0, -1.0);
        if (i == 181) interact(c, fb, 1);
        // ... into the second player; with pvp off (208 to 218) the blow is refused
        if (i == 208) {
            c.server.setPvpEnabled(false);
            c.lines.add("pvp i:208 i:0");
        }
        if (i == 209) fb = proj(c, 0, 0, c.p.x, y, c.p.z + 2.0, 0.0, 0.0, -1.0);
        if (i == 210) interact(c, fb, 1);
        if (i == 218) {
            c.server.setPvpEnabled(true);
            c.lines.add("pvp i:218 i:1");
        }
        if (i == 200) fb = proj(c, 0, 0, c.p.x, y, c.p.z + 2.0, 0.0, 0.0, -1.0);
        if (i == 201) interact(c, fb, 1);
        // a skull with no shooter hits the second player; a punched fireball kills it
        if (i == 215) proj(c, 2, 0, c.p.x + 3.5, y, c.p.z + 7.0, -1.0, 0.0, 0.0);
        if (i == 225) fb = proj(c, 0, 0, c.p.x, y, c.p.z + 2.0, 0.0, 0.0, -1.0);
        if (i == 226) interact(c, fb, 1);
        // fireballs and a skull with no shooter against a boat, a minecart and two bats (all other hits are of the kinds above)
        if (i == 235) {
            oent(c, 41, c.p.x, py, c.p.z + 5.0);
            oent(c, 42, c.p.x, py + 0.35, c.p.z + 9.0);
        }
        if (i == 237) {
            proj(c, 0, 0, c.p.x + 3.5, py, c.p.z + 5.0, -1.0, 0.0, 0.0);
            proj(c, 0, 0, c.p.x + 3.5, y, c.p.z + 9.0, -1.0, 0.0, 0.0);
            // (the bats are made with the shots; the shots are fast, a bat flies off at once)
            oent(c, 65, c.p.x, py + 1.0, c.p.z + 13.0);
            oent(c, 65, c.p.x, py + 1.0, c.p.z - 6.0);
            proj(c, 0, 0, c.p.x + 1.4, py + 1.0, c.p.z + 13.0, -1.0, 0.0, 0.0, -1.5);
            proj(c, 2, 0, c.p.x + 1.4, py + 1.0, c.p.z - 6.0, -1.0, 0.0, 0.0, -1.5);
        }
        // splash potions with no thrower on bats: poison (an effect), harming 1 block off (damage scaled by the distance), healing
        if (i == 255) {
            oent(c, 65, c.p.x, py + 1.0, c.p.z + 6.0);
            oent(c, 16, c.p.x, py + 1.5, c.p.z + 6.0, 16388);
        }
        if (i == 262) {
            oent(c, 65, c.p.x, py + 1.0, c.p.z + 6.0);
            oent(c, 16, c.p.x + 1.0, py + 1.5, c.p.z + 6.0, 16396);
        }
        if (i == 268) oent(c, 16, c.p.x + 1.0, py + 1.5, c.p.z + 6.0, 16389);
        // a ghast's fireball (no shooter) deflected by the first player's snowball, then by his arrow (fired by hand, with him as the
        // shooter): it flies along his look vector into a pig and the player is its shooter
        if (i == 272) {
            c.p.inventory.items[1] = new net.minecraft.item.ItemStack(332, 16, 0);
            c.lines.add("held i:272 i:1 i:332 i:16 i:0");
            selectSlot(c, 1);
        }
        if (i == 274) fb = proj(c, 0, 0, c.p.x, y, c.p.z + 3.5, 0.0, 0.0, -1.0);
        if (i == 275) {
            mob(c, 90, c.p.x, py, c.p.z + 8.0);
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 332, 16, 0, 0.5F, 1.0F, 0.5F));
        }
        if (i == 290) fb = proj(c, 0, 0, c.p.x, y, c.p.z + 3.5, 0.0, 0.0, -1.0);
        if (i == 291) {
            mob(c, 90, c.p.x, py, c.p.z + 8.0);
            arrow(c, 1);
        }
        // a dispenser's arrow (no shooter: its own attacker) only marks a fireball damaged; the fireball goes on and hits the player
        if (i == 300) proj(c, 0, 0, c.p.x, y, c.p.z + 3.5, 0.0, 0.0, -1.0);
        if (i == 301) arrow(c, 0);
    }
}
