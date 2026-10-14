package oracle;

import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "farmland" (D196): {@code FarmlandBlock.onFallenOn} (a player or a mob landing on farmland: a draw of
 * {@code World.random.nextFloat() < fallDistance - 0.5F}; the block turns to dirt; a mob needs the mobGriefing rule, after
 * the draw). At 2 a stone ring and a two-deep pit are built under the player (a survival player; wet farmland at the
 * bottom) and three more pits on the stage at z + 3. The client falls into its pit (tick 6), and for each further trial
 * jumps to a height above the floor and falls again (the farmland put back, {@code putlate}, one tick before): heights 1.0,
 * 1.0, 0.8, 1.2, 0.5 and 1.6. Then pigs are dropped into the pits (110: rule on, trampled; 125: rule off since 124, a draw
 * and nothing else; a cow at 145 with the rule on again). {@code Item.random} is pinned at tick 1. A second player joins at 40.
 * Records: {@code putlate i:tick i:x i:y i:z i:id i:meta}, {@code mobat i:tick i:kind d:x d:y d:z f:yaw},
 * {@code rule i:tick i:0/1} (mobGriefing).
 */
final class ScenarioFarmland extends StageBase {
    static final int D = 2;
    double fx, fy, fz, vy, bottom;
    boolean falling = false;
    final int[] trialTick = {6, 20, 34, 48, 62, 76, 90};
    final double[] trialH = {-1.0, 1.0, 1.0, 0.8, 1.2, 0.5, 1.6};

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void putLate(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    /** A stone ring around (x, z) from the bottom of the pit to the floor. */
    void ring(Ctx c, int x, int z) {
        fill(c, x - 1, py - D - 1, z - 1, x + 1, py - 1, z + 1, 1);
    }

    /** The air column and the wet farmland at the bottom. */
    void carve(Ctx c, int x, int z) {
        fill(c, x, py - D, z, x, py - 1, z, 0);
        put(c, x, py - D - 1, z, 60, 7);
    }

    void mobAt(Ctx c, int kind, int x, int z, double h) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        double y = py - D + h;
        m.setPositionAndAngles(x + 0.5, y, z + 0.5, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("mobat i:" + c.i + " i:" + kind + " d:" + hex(x + 0.5) + " d:" + hex(y) + " d:" + hex(z + 0.5) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)));
    }

    void rule(Ctx c, boolean on) {
        c.world.getGameRules().set("mobGriefing", on ? "true" : "false");
        c.lines.add("rule i:" + c.i + " i:" + (on ? 1 : 0));
    }

    void pos(Ctx c, double y, boolean ground) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(fx, y, y + 1.62, fz, c.p.yaw, c.p.pitch, ground));
    }

    void before(Ctx c) throws Exception {
        if (c.i == 1) {
            standStill(c);
            PotionUtil.pinItemRandom(c, 195);
            return;
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            ring(c, px, pz);
            ring(c, px - 2, pz + 3);
            ring(c, px + 2, pz + 3);
            ring(c, px, pz + 3);
            carve(c, px, pz);
            carve(c, px - 2, pz + 3);
            carve(c, px + 2, pz + 3);
            carve(c, px, pz + 3);
            fx = c.p.x;
            fy = c.p.y;
            fz = c.p.z;
            bottom = py - D;
        }
        // the client: standing, jumping to a height, falling with the player's gravity
        boolean sent = false;
        for (int k = 0; k < trialTick.length; k++) {
            if (k > 0 && c.i == trialTick[k] - 1) putLate(c, px, py - D - 1, pz, 60, 7);
            if (c.i == trialTick[k]) {
                falling = true;
                vy = 0.0;
                if (trialH[k] > 0) {
                    fy = bottom + trialH[k];
                    pos(c, fy, false);
                    sent = true;
                }
            }
        }
        if (falling && !sent) {
            vy = (vy - 0.08) * 0.98;
            double ny = fy + vy;
            boolean ground = false;
            if (ny <= bottom) {
                ny = bottom;
                ground = true;
                falling = false;
            }
            fy = ny;
            pos(c, ny, ground);
            sent = true;
        }
        if (!sent) standStill(c);
        // the mobs
        if (c.i == 110) mobAt(c, 90, px - 2, pz + 3, 2.0);
        if (c.i == 124) rule(c, false);
        if (c.i == 125) mobAt(c, 90, px + 2, pz + 3, 2.0);
        if (c.i == 144) rule(c, true);
        if (c.i == 145) mobAt(c, 92, px, pz + 3, 0.9);
    }
}
