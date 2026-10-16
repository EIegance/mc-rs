package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "walk" (D127): a real vanilla trace of player movement. No move packets are sent; the server player's own
 * body is driven directly each tick, exactly what {@code InputClientPlayerEntity} leaves in the fields before
 * {@code LivingEntity.mobTick} reads them: {@code forwardSpeed} / {@code sidewaysSpeed} (the keyboard input, already
 * scaled by 0.3 while sneaking), {@code jumping}, the sneaking and sprinting flags, the yaw, the abilities' flying flag,
 * and (flying) the client's -0.15 / +0.15 vertical velocity for the sneak / jump key. Every tick's input is recorded
 * as {@code winput i:tick f:forward f:strafe z:jump z:sneak z:sprint f:yaw z:flying z:canFly z:invulnerable}; a lane's
 * start (the player is moved by hand, velocity and fall distance cleared) as {@code wtp i:tick d:x d:y d:z f:yaw}.
 *
 * <p>Eight lanes of stone 7 wide, 8 blocks apart (blocks set with flags 2, recorded as {@code wfill i:tick x0 y0 z0 x1
 * y1 z1 i:id i:meta}): 0 flat (walk, coast, sprint, jump, sprint-jump with a yaw, strafe, back), 1 a wall, 2 a half
 * slab, a stair and a block (step up, jump onto), 3 a ledge (sneaking stops at the edge; walking off falls 2 blocks),
 * 4 a pool 3 deep (swim, jump up, climb out), 5 a ladder up a wall (climb, hold with sneak, slide), 6 creative flight,
 * 7 a lava pool (invulnerable). Each tick the probe calls {@code tickPlayer()} itself (no move packets: the server runs it only from the packet
 * handler); no second player, no entity states.
 */
final class ScenarioWalk extends Scenario {
    static final int[] LEN = {170, 60, 110, 130, 100, 110, 130, 50};
    static final int FIRST = 3;
    int px, py, pz;
    int[] start = new int[LEN.length + 1];

    boolean secondPlayer() {
        return false;
    }

    boolean estates() {
        return false;
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta);
    }

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void build(Ctx c) {
        px = MathHelper.floor(c.p.x);
        py = MathHelper.floor(c.p.y);
        pz = MathHelper.floor(c.p.z);
        for (int k = 0; k < 8; k++) {
            int bx = px + 8 * k;
            int lz = k == 0 || k == 6 ? 50 : 26;
            // the air to head height and above, then the floor
            fill(c, bx - 3, py, pz - 2, bx + 3, py + (k == 5 ? 12 : 5), pz + lz, 0, 0);
            fill(c, bx - 3, py - 1, pz - 2, bx + 3, py - 1, pz + lz, 1, 0);
            if (k == 1) fill(c, bx - 3, py, pz + 6, bx + 3, py + 2, pz + 6, 1, 0);
            if (k == 2) {
                fill(c, bx - 3, py, pz + 4, bx + 3, py, pz + 4, 44, 0);
                fill(c, bx - 3, py, pz + 8, bx + 3, py, pz + 8, 53, 2);
                fill(c, bx - 3, py, pz + 12, bx + 3, py, pz + 12, 1, 0);
            }
            if (k == 3) {
                // the ledge: the floor ends after 6 blocks, 2 blocks lower another one
                fill(c, bx - 3, py - 4, pz + 7, bx + 3, py - 3, pz + lz, 1, 0);
                fill(c, bx - 3, py - 2, pz + 7, bx + 3, py - 1, pz + lz, 0, 0);
            }
            if (k == 4) {
                fill(c, bx - 3, py - 4, pz - 2, bx + 3, py - 2, pz + lz, 1, 0);
                fill(c, bx - 1, py - 3, pz + 4, bx + 1, py - 1, pz + 10, 9, 0);
            }
            if (k == 5) {
                fill(c, bx - 3, py, pz + 5, bx + 3, py + 10, pz + 5, 1, 0);
                fill(c, bx, py, pz + 4, bx, py + 8, pz + 4, 65, 2);
            }
            if (k == 7) {
                fill(c, bx - 3, py - 3, pz - 2, bx + 3, py - 2, pz + lz, 1, 0);
                fill(c, bx - 1, py - 2, pz + 4, bx + 1, py - 1, pz + 8, 11, 0);
            }
        }
    }

    void before(Ctx c) throws Exception {
        if (c.i == 1) c.world.getGameRules().set("doMobSpawning", "false");
        if (c.i == 2) {
            build(c);
            start[0] = FIRST;
            for (int k = 0; k < LEN.length; k++) start[k + 1] = start[k] + LEN[k];
        }
        if (c.i < FIRST) return;
        int k = 0;
        while (k < LEN.length && c.i >= start[k + 1]) k++;
        if (k >= LEN.length) return;
        int t = c.i - start[k];
        double x = px + 8 * k + 0.5, y = py, z = pz + (k == 3 ? 3.5 : 0.5);
        if (t == 0) {
            // a client-like body: eye height 1.62 (y is the eye), step height 0.5 (the server player has neither)
            c.p.eyeHeight = 1.62F;
            c.p.stepHeight = 0.5F;
            c.p.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
            c.p.velocityX = 0.0;
            c.p.velocityY = 0.0;
            c.p.velocityZ = 0.0;
            c.p.fallDistance = 0.0F;
            c.lines.add("wtp i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(0.0F));
        }
        float fwd = 0.0F, strafe = 0.0F, yaw = 0.0F;
        boolean jump = false, sneak = false, sprint = false;
        boolean canFly = k == 6, invul = k == 7;
        boolean flying = c.p.abilities.flying;
        switch (k) {
            case 0:
                if (t >= 5 && t < 25) fwd = 1.0F;
                if (t >= 35 && t < 55) {
                    fwd = 1.0F;
                    sprint = true;
                }
                if (t >= 70 && t < 90) {
                    fwd = 1.0F;
                    jump = true;
                }
                if (t >= 100 && t < 120) {
                    fwd = 1.0F;
                    sprint = true;
                    jump = true;
                    yaw = 20.0F;
                }
                if (t >= 120 && t < 160) {
                    fwd = 1.0F;
                    sprint = t < 150;
                    jump = t < 145;
                    yaw = -20.0F;
                    if (t >= 130 && t < 145) strafe = 1.0F;
                }
                if (t >= 160) fwd = -1.0F;
                break;
            case 1:
                if (t >= 5 && t < 35) fwd = 1.0F;
                if (t >= 35 && t < 45) {
                    fwd = 1.0F;
                    jump = true;
                }
                if (t >= 45) {
                    fwd = 1.0F;
                    strafe = 1.0F;
                    sprint = true;
                }
                break;
            case 2:
                if (t >= 5) fwd = 1.0F;
                if (t >= 55) jump = true;
                break;
            case 3:
                if (t >= 5 && t < 95) {
                    fwd = (float) (1.0F * 0.3);
                    sneak = true;
                }
                if (t >= 95 && t < 100) sneak = true;
                if (t >= 100 && t < 120) fwd = 1.0F;
                if (t >= 120) {
                    fwd = (float) (1.0F * 0.3);
                    sneak = true;
                }
                break;
            case 4:
                if (t >= 5) fwd = 1.0F;
                if (t >= 35 && t < 75) jump = true;
                break;
            case 5:
                if (t >= 5 && t < 85) fwd = 1.0F;
                if (t >= 85 && t < 100) {
                    fwd = (float) (1.0F * 0.3);
                    sneak = true;
                }
                break;
            case 6:
                if (t >= 10 && t < 105) flying = true;
                if (t >= 105) flying = false;
                if (t >= 10 && t < 25) jump = true;
                if (t >= 25 && t < 65) fwd = 1.0F;
                if (t >= 45 && t < 65) sprint = true;
                if (t >= 65 && t < 85) sneak = true;
                if (flying && c.p.onGround && t > 12) flying = false;
                break;
            case 7:
                if (t >= 5) fwd = 1.0F;
                if (t >= 25) jump = true;
                break;
        }
        if (t == 0) flying = false;
        c.p.abilities.canFly = canFly;
        c.p.abilities.invulnerable = invul;
        c.p.abilities.flying = flying;
        c.p.yaw = yaw;
        c.p.forwardSpeed = fwd;
        c.p.sidewaysSpeed = strafe;
        c.p.setJumping(jump);
        c.p.setSneaking(sneak);
        if (c.p.isSprinting() != sprint) c.p.setSprinting(sprint);
        if (sneak && c.p.eyeHeightSneakOffset < 0.2F) c.p.eyeHeightSneakOffset = 0.2F;
        if (flying) {
            if (sneak) c.p.velocityY -= 0.15;
            if (jump) c.p.velocityY += 0.15;
        }
        c.lines.add("winput i:" + c.i + " f:" + f(fwd) + " f:" + f(strafe) + " z:" + (jump ? 1 : 0) + " z:" + (sneak ? 1 : 0) + " z:" + (sprint ? 1 : 0)
                + " f:" + f(yaw) + " z:" + (flying ? 1 : 0) + " z:" + (canFly ? 1 : 0) + " z:" + (invul ? 1 : 0));
        // the server only runs PlayerEntity.tick from a move packet's handler (ServerPlayerEntity.tickPlayer); call it by hand
        c.p.tickPlayer();
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
