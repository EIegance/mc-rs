package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.projectile.ArrowEntity;
import net.minecraft.entity.projectile.FireballEntity;
import net.minecraft.entity.projectile.ProjectileEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "cov3a" (COV3a, the projectile and falling-block lines the coverage run never reached): one arena round the player (a floor of
 * glass: an explosion's fire needs an opaque block under the air cell, and {@code Explosion}'s own {@code Random} is clock-seeded, so a
 * fireball's blast must never find one; mobGriefing off), several zones, one golden.
 * <ul>
 * <li>Spokes (the player stands at the centre and turns to {@code yaw} with a move packet; a ghast fireball with no shooter is put
 * 2 blocks in front, flying at him, and punched one tick later, so the player becomes its shooter and it flies along his look vector
 * into the target 9 blocks away): survival 0 a boat (+z), 1 a minecart (-x), 2 a chest minecart (-z), 3 a painting on a wall (+x; a
 * second painting on the same wall is hit by a falling anvil at tick 100); creative (from 150) 4 a minecart, 5 a boat, 6 a painting on
 * a wall (-z), 7 a falling sand block (+x, 4 blocks): {@code ProjectileEntity.takeDamage}/{@code onHit} against each, the shooter
 * being a survival or a creative player ({@code DecorationEntity}, minecart and boat {@code takeDamage}).</li>
 * <li>Arrows with no shooter at a cactus (side and top) and soul sand (top and side), 20 to 26: {@code Block.onEntityCollision} of the
 * block an arrow is stuck in.</li>
 * <li>Two bats, each shot by the player's arrows (made by hand, 40 to 46): {@code BatEntity.takeDamage(arrow)}.</li>
 * <li>Anvils (60 to 100; metadata 0, 4, 8: the damage bits): twelve on the bare floor, 16 to 27 blocks up (the landing damages an anvil
 * with a chance of 0.05 + 0.05 * the fall distance, and every entity Random's first float is about 0.83); four 10 blocks up on minecarts,
 * an item and an orb (those two in a pit of stone, so they stay under the anvil), one on an ender crystal, one on a painting.</li>
 * </ul>
 * Records: the stage's ({@code fill}, {@code put}, {@code putlate}, {@code give}, {@code gamemode}, {@code rule}, {@code arrowat},
 * {@code clientpkt}), {@code oent} (as the dimension soaks: 1 item, 2 orb, 41 boat, 42 and 43 minecarts, 65 bat), {@code nparrow}
 * (shooter -1: the first player), {@code npproj} (kind 0), {@code npcrystal}. 330 ticks, no second player.
 */
final class ScenarioCov3a extends StageBase {
    static final int[] SPOKE_YAW = {0, 90, 180, 270, 0, 90, 180, 270};
    int fb = -1, bat1 = -1, bat2 = -1;

    boolean secondPlayer() {
        return false;
    }

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void late(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    int oent(Ctx c, int kind, double x, double y, double z, int extra) {
        Entity e = Dimmake.make(c.world, kind, x, y, z, 0.0, 0.0, 0.0, extra);
        c.world.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(0.0) + " d:" + hex(0.0) + " d:" + hex(0.0) + " i:" + extra);
        return e.networkId;
    }

    void arrowAt(Ctx c, double x, double y, double z, double dx, double dy, double dz) {
        ArrowEntity a = new ArrowEntity(c.world, x, y, z);
        a.dispense(dx, dy, dz, 1.5F, 1.0F);
        c.world.addEntity(a);
        c.lines.add("arrowat i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(dx) + " d:" + hex(dy) + " d:" + hex(dz) + " f:" + hexf(1.5F) + " f:" + hexf(1.0F));
    }

    /** The player's arrow ({@code nparrow}, shooter -1) from {@code (x, y, z)} along {@code (dx, dy, dz)}. */
    void playerArrow(Ctx c, double x, double y, double z, double dx, double dy, double dz) {
        ArrowEntity a = new ArrowEntity(c.world, x, y, z);
        a.dispense(dx, dy, dz, 1.5F, 0.0F);
        a.shooter = c.p;
        c.world.addEntity(a);
        c.lines.add("nparrow i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(dx) + " d:" + hex(dy) + " d:" + hex(dz) + " f:" + hexf(1.5F) + " f:" + hexf(0.0F) + " i:-1");
    }

    /** A large fireball with no shooter ({@code npproj} kind 0), flying at the player from {@code (x, y, z)} along {@code (ax, ay, az)}. */
    int fireball(Ctx c, double x, double y, double z, double ax, double ay, double az) {
        ProjectileEntity b = new FireballEntity(c.world);
        b.setPositionAndAngles(x, y, z, b.yaw, b.pitch);
        b.setPosition(x, y, z);
        double len = MathHelper.sqrt(ax * ax + ay * ay + az * az);
        b.accelerationX = ax / len * 0.1;
        b.accelerationY = ay / len * 0.1;
        b.accelerationZ = az / len * 0.1;
        c.world.addEntity(b);
        c.lines.add("npproj i:" + c.i + " i:0 i:0 d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(ax) + " d:" + hex(ay) + " d:" + hex(az));
        return b.networkId;
    }

    /** The target of spoke {@code k}: 9 blocks from the player along its look vector. */
    double tx(int k) {
        int yaw = SPOKE_YAW[k];
        return px + 0.5 + (yaw == 90 ? -9.0 : yaw == 270 ? 9.0 : 0.0);
    }

    double tz(int k) {
        int yaw = SPOKE_YAW[k];
        return pz + 0.5 + (yaw == 0 ? 9.0 : yaw == 180 ? -9.0 : 0.0);
    }

    int start(int k) {
        return 30 + 28 * k + (k >= 4 ? 8 : 0);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 3141);
            c.world.getGameRules().set("mobGriefing", "false");
            c.lines.add("rule i:1 i:0");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 14, py, pz - 14, px + 40, py + 16, pz + 26, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 40, py - 1, pz + 26, 20);
            // the strip over the tall anvil drops
            fill(c, px + 16, py + 17, pz - 10, px + 40, py + 30, pz - 10, 0);
            // bedrock under the player (the fake client never moves)
            put(c, px, py - 1, pz, 7, 0);
            // the +x wall: x = px + 6, z in pz - 6 .. pz + 6, 4 high
            fill(c, px + 6, py, pz - 6, px + 6, py + 3, pz + 6, 1);
            // the cactus on sand, the soul sand (a floor block and a pillar)
            put(c, px - 8, py - 1, pz + 16, 12, 0);
            put(c, px - 8, py, pz + 16, 81, 0);
            put(c, px - 8, py - 1, pz + 19, 88, 0);
            put(c, px - 4, py, pz + 19, 88, 0);
            // pits for an item (ax + 4) and an orb (ax + 8) under anvils: stone on four sides, so they stay in the anvil's column
            for (int cx : new int[]{px + 17 + 4, px + 17 + 8}) {
                for (int y = py; y <= py + 1; y++) {
                    put(c, cx - 1, y, pz - 4, 1, 0);
                    put(c, cx + 1, y, pz - 4, 1, 0);
                    put(c, cx, y, pz - 5, 1, 0);
                    put(c, cx, y, pz - 3, 1, 0);
                }
            }
            // two paintings on the +x wall (fireball target, anvil target) and two for the creative round
            give(c, 1, 321, 4, 0);
            select(8, 1);
            click(10, px + 6, py, pz, 4);
            click(12, px + 6, py, pz + 4, 4);
            // the creative round's painting on the -z wall (built at 152)
            select(153, 1);
            click(156, px, py, pz - 6, 3);
        }
        runPlan(c);
        // the arrows at the cactus and the soul sand
        if (i == 20) arrowAt(c, px - 5.5, py + 0.5, pz + 16.5, -1.0, 0.0, 0.0);
        if (i == 22) arrowAt(c, px - 7.5, py + 3.0, pz + 16.5, 0.0, -1.0, 0.0);
        if (i == 24) arrowAt(c, px - 7.5, py + 3.0, pz + 19.5, 0.0, -1.0, 0.0);
        if (i == 26) arrowAt(c, px - 1.5, py + 0.5, pz + 19.5, -1.0, 0.0, 0.0);
        // two bats, shot by the player
        // (a tick of its own for each kind of record: the replay adds the kinds in a fixed order)
        if (i == 39) bat1 = oent(c, 65, px + 4.5, py + 1.0, pz + 22.5, 0);
        if (i == 43) bat2 = oent(c, 65, px + 10.5, py + 1.0, pz + 22.5, 0);
        if (i == 40 || i == 44 || i == 45 || i == 46) {
            Entity b = entity(c, i == 40 ? bat1 : bat2);
            if (b != null && !b.removed) playerArrow(c, b.x - 1.4, b.y + 0.4, b.z, 1.0, 0.0, 0.0);
        }
        // the anvils (zone A: x from px + 17), 10 blocks up; targets on the floor
        int ax = px + 17;
        if (i == 56) {
            oent(c, 42, ax + 0.5, py + 0.35, pz - 3.5, 0);
            oent(c, 1, ax + 4.5, py + 0.3, pz - 3.5, 0);
            oent(c, 2, ax + 8.5, py + 0.3, pz - 3.5, 5);
            oent(c, 42, ax + 12.5, py + 0.35, pz - 3.5, 0);
        }
        if (i == 57) {
            Entity cr = net.minecraft.entity.Entities.create(200, c.world);
            cr.setPositionAndAngles(px + 35.5, py, pz + 10.5, 0.0F, 0.0F);
            c.world.addEntity(cr);
            c.lines.add("npcrystal i:" + i + " d:" + hex(px + 35.5) + " d:" + hex(py) + " d:" + hex(pz + 10.5) + " f:" + hexf(0.0F));
        }
        // twelve anvils on the bare floor, 16 to 27 blocks up: the chance that one is damaged on landing is 0.05 + 0.05 * (the fall
        // distance - 1 rounded up) against the anvil's first float, which is about 0.83 for all (the entities' Randoms are seeded with
        // the entity count: nearby seeds give nearly the same first float), so the height decides which ones are damaged; the metadata
        // cycles 0, 4, 8 (8 plus a damage breaks)
        for (int k = 0; k < 12; k++) {
            if (i == 60 + k) late(c, ax + 2 * k, py + 16 + k, pz - 10, 145, 4 * (k % 3), 3);
        }
        if (i == 66) late(c, ax + 0, py + 10, pz - 4, 145, 0, 3);
        if (i == 67) late(c, ax + 4, py + 10, pz - 4, 145, 4, 3);
        if (i == 68) late(c, ax + 8, py + 10, pz - 4, 145, 8, 3);
        if (i == 69) late(c, ax + 12, py + 10, pz - 4, 145, 4, 3);
        if (i == 70) late(c, px + 35, py + 10, pz + 10, 145, 0, 3);
        // an anvil over the second painting on the +x wall (z = pz + 4)
        if (i == 100) late(c, px + 5, py + 10, pz + 4, 145, 0, 3);
        // the spokes
        for (int k = 0; k < 8; k++) {
            int s = start(k);
            if (i == s - 4) spawnTarget(c, k);
            if (i == s) look(c, (float) SPOKE_YAW[k]);
            if (i == s + 1) {
                double dx = -sin(SPOKE_YAW[k]), dz = cos(SPOKE_YAW[k]);
                // 2 blocks in front of the player, flying at him
                fb = fireball(c, px + 0.5 + 2.0 * dx, py + 0.8, pz + 0.5 + 2.0 * dz, -dx, 0.0, -dz);
                // spoke 7: a sand block put in the air 4 blocks east; it becomes a falling block two ticks later and is falling
                // through the fireball's height when the fireball arrives (a falling block has a collision box; a primed TNT, tried
                // before, has none and the fireball flew through it)
                if (k == 7) late(c, px + 4, py + 1, pz, 12, 0, 3);
            }
            if (i == s + 2) interact(c, fb, 1);
        }
        if (i == 150) {
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:150 i:1");
        }
        // the -z wall of the creative round
        if (i == 152) {
            for (int x = px - 3; x <= px + 3; x++) for (int y = py; y <= py + 3; y++) late(c, x, y, pz - 6, 1, 0, 2);
        }
    }

    void look(Ctx c, float yaw) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, yaw, c.p.pitch, true));
    }

    static int sin(int deg) {
        return deg == 90 ? 1 : deg == 270 ? -1 : 0;
    }

    static int cos(int deg) {
        return deg == 0 ? 1 : deg == 180 ? -1 : 0;
    }

    /** The thing spoke {@code k} fires at. */
    void spawnTarget(Ctx c, int k) {
        double x = tx(k), z = tz(k);
        switch (k) {
            case 0: oent(c, 41, x, py, z, 0); break;
            case 1: oent(c, 42, x, py + 0.35, z, 0); break;
            case 2: oent(c, 43, x, py + 0.35, z, 1); break;
            case 4: oent(c, 42, x, py + 0.35, z, 0); break;
            case 5: oent(c, 41, x, py, z, 0); break;
            default: break;
        }
    }
}
