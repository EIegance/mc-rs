package oracle;

import java.io.DataOutputStream;
import java.util.ArrayList;
import java.util.List;

import net.minecraft.entity.Entity;
import net.minecraft.network.packet.Packet;
import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.server.world.ServerWorld;

/**
 * A PlayerProbe scenario in a file of its own: the PlayerProbe variant named {@code foo} is the class
 * {@code oracle.ScenarioFoo} (first letter upper-cased) when PlayerProbe has no built-in block for it. Parallel slices
 * each add one file here (and one suite file in {@code oracle/suites/}) instead of editing PlayerProbe and oracle.py.
 *
 * <p>{@link #before} runs at every iteration {@code i} (1..n) before tick {@code i}, after the built-in variants' blocks
 * and before the second player's login at 40, exactly where a built-in variant block would run. Keep state in
 * instance fields. Every line added to {@code c.lines} goes into the golden.
 *
 * <pre>
 * final class ScenarioShear2 extends Scenario {
 *     int[] ids;
 *     void before(Ctx c) throws Exception {
 *         standStill(c);                                   // a move packet every tick, mob spawning off
 *         if (c.i == 2) ids = placeMobs(c, 91, 92);        // a sheep and a cow level with the player
 *         if (c.i == 20) interact(c, ids[0], 0);           // a right-click on the sheep
 *     }
 * }
 * </pre>
 */
abstract class Scenario {
    /** What a scenario sees at one iteration. */
    static final class Ctx {
        DedicatedServer server;
        ServerWorld world;
        ServerPlayerEntity p;
        PlayerProbe.Fake conn;
        /** The second player's connection (null before 40). */
        PlayerProbe.Fake conn2;
        List<String> lines;
        int i;
    }

    abstract void before(Ctx c) throws Exception;

    /** A second player joins between ticks 39 and 40 (default yes). */
    boolean secondPlayer() {
        return true;
    }

    /** Every non-player entity's state is recorded after each tick (`estate`, default yes). */
    boolean estates() {
        return true;
    }

    /**
     * Whether the per-tick NBT hash of every entity ({@code enbt}, EnbtProbe) is recorded. Writing an entity's NBT is not free
     * of side effects in the original (stack tags are renamed, equipment modifiers come off and go on again), and a scenario that
     * depends on a long chain of chance can take another course for it: Survival2 (14 lives, the first never ends in the capture
     * with the hash on).
     */
    boolean enbt() {
        return true;
    }

    /**
     * Whether the per-tick NBT hash of every player ({@code pnbt}, {@code npnbt}, {@code xpnbt}: EnbtProbe.recordPlayer) is
     * recorded. Off by default (older goldens stay valid: writing the data renames the inventory's stack tags, which makes the
     * next tick's menu sync resend them); a scenario opts in, or the environment variable ORACLE_PNBT is set.
     */
    boolean pnbt() {
        return false;
    }

    /**
     * Whether the overworld's {@code Vec3dPool} is recorded after each tick ({@code vpool i:tick i:size i:sizeThisTick i:activeSize
     * i:ticks}): the number of vectors the pool holds (its high-water mark) and the number the tick took from it. An explosion's player
     * velocity is a pooled vector: a new one turns a -0.0 into 0.0, a reused one keeps it (B3).
     */
    boolean poolStats() {
        return false;
    }

    /** The scenario class for a variant name, or null (a built-in variant or none). */
    static Scenario byName(String variant) {
        if (variant == null || variant.isEmpty()) return null;
        String cls = "oracle.Scenario" + Character.toUpperCase(variant.charAt(0)) + variant.substring(1);
        try {
            return (Scenario) Class.forName(cls).getDeclaredConstructor().newInstance();
        } catch (ClassNotFoundException e) {
            return null;
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
    }

    // ---- helpers the scenarios share ----

    /** What the standing client sends every tick: its position at 1, then on-ground move packets; at 1 also the
     * gamerule doMobSpawning off (the probe's suites keep natural spawning out unless a scenario wants it). */
    static void standStill(Ctx c) throws Exception {
        if (c.i == 1) {
            PlayerProbe.queue(c.conn, c.lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            c.world.getGameRules().set("doMobSpawning", "false");
        } else {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new DataOutputStream(bo).writeBoolean(true);
            Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, mv);
        }
    }

    /** Mobs of the given entity ids on the first spots around the player that are level with its feet (not
     * initialized), recorded as {@code mob i:<kind> d:x d:y d:z f:yaw}; returns their network ids (fewer when fewer
     * spots are level). */
    static int[] placeMobs(Ctx c, int... kinds) {
        int[][] spots = {{1, 0}, {0, 1}, {-1, 0}, {0, -1}, {1, 1}, {-1, 1}, {1, -1}, {-1, -1}, {2, 0}, {0, 2}, {-2, 0}, {0, -2}};
        List<int[]> at = new ArrayList<int[]>();
        int fy = net.minecraft.util.math.MathHelper.floor(c.p.y);
        for (int[] o : spots) {
            if (at.size() == kinds.length) break;
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x) + o[0], bz = net.minecraft.util.math.MathHelper.floor(c.p.z) + o[1];
            if (c.world.getSurfaceHeight(bx, bz) == fy) at.add(new int[]{kinds[at.size()], bx, bz});
        }
        int[] ids = new int[at.size()];
        int k = 0;
        for (int[] a : at) {
            int by = c.world.getSurfaceHeight(a[1], a[2]);
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(a[0], c.world);
            float yaw = 90.0F * k;
            m.setPositionAndAngles(a[1] + 0.5, by, a[2] + 0.5, yaw, 0.0F);
            c.world.addEntity(m);
            ids[k++] = m.networkId;
            c.lines.add("mob i:" + a[0] + " d:" + Long.toHexString(Double.doubleToRawLongBits(a[1] + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(a[2] + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)));
        }
        return ids;
    }

    /** The client's PlayerInteractEntityPacket (action 0 a right-click, 1 an attack; an attack is preceded by the
     * swing animation, as the client sends it). */
    static void interact(Ctx c, int target, int action) throws Exception {
        if (action == 1) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.EntityAnimationPacket(c.p, 1));
        net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
        pie.playerId = c.p.networkId;
        pie.targetId = target;
        pie.action = action;
        PlayerProbe.queue(c.conn, c.lines, c.i, pie);
    }

    /** The client changing its hotbar slot. */
    static void selectSlot(Ctx c, int slot) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.SelectSlotPacket(slot));
    }

    /** The entity with a network id in the world, or null. */
    static Entity entity(Ctx c, int networkId) {
        for (Object o : c.world.entities) {
            if (((Entity) o).networkId == networkId) return (Entity) o;
        }
        return null;
    }
}
