package oracle;

import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "nonether" (S4, suite worldnonether with {@code allow-nether=false}): {@code MinecraftServer.tickWorlds} ticks the Nether and the
 * End only when {@code isNetherAllowed()}, and {@code Entity.baseTick} leaves {@code inPortal} set (nothing decays, nobody travels) when it
 * is not. A lit nether portal stands three blocks in front of the player; flint and steel lights it at 5, the client walks in from 8
 * (12 ticks along z) and stands in it for the rest of the run, a pig is made inside it at 20. Nothing changes dimension: the packets, the
 * player's state and the entities match the overworld-only run, and the Nether's own state (recorded as {@code nstate i:tick l:randomSeed
 * i:pendingTicks i:randomTickLCG}) never moves because it is never ticked. The Nether's unseeded fields are pinned at 1 as
 * {@code ScenarioPortal} does ({@code netherrandom l:77}).
 */
final class ScenarioNonether extends StageMode {
    java.lang.reflect.Field fSeed, fPending, fLcg, fRandom;

    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        ServerWorld nw = c.server.worlds[1];
        if (i == 1) {
            fRandom = Names.field(net.minecraft.world.World.class, "random");
            fRandom.setAccessible(true);
            fSeed = java.util.Random.class.getDeclaredField("seed");
            fSeed.setAccessible(true);
            fPending = Names.field(ServerWorld.class, "scheduledTicksInOrder");
            fPending.setAccessible(true);
            fLcg = Names.field(net.minecraft.world.World.class, "randomTickLCG");
            fLcg.setAccessible(true);
            ((java.util.Random) fRandom.get(nw)).setSeed(77L);
            c.lines.add("netherrandom l:77");
            fLcg.setInt(nw, ServerProbe.TICK_LCG);
            java.lang.reflect.Field cool = Names.field(net.minecraft.world.World.class, "ambientSoundCooldown");
            cool.setAccessible(true);
            cool.setInt(nw, ServerProbe.TICK_SOUND_COOLDOWN);
            PotionUtil.pinItemRandom(c, 301);
            // nine chunks of the Nether are loaded (their generation draws from the pinned Random and the scheduled ticks of a lava source in
            // the middle one have their 17 x 17 area loaded): a Nether that was ticked would run them
            for (int cx = -1; cx <= 1; cx++) {
                for (int cz = -1; cz <= 1; cz++) {
                    nw.getChunkAt(cx, cz);
                    c.lines.add("nload i:" + cx + " i:" + cz);
                }
            }
            // and a lava source set in the air there: its tick is scheduled, a ticked Nether would let it flow
            nw.setBlockWithMetadata(8, 70, 8, 11, 0, 2);
            c.lines.add("nfill i:1 i:8 i:70 i:8 i:8 i:70 i:8 i:11");
        }
        if (i >= 8 && i < 20) {
            // the client walks along z toward the portal
            PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z + 0.25, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 4, py, pz - 2, px + 5, py + 5, pz + 8, 0);
            fill(c, px - 4, py - 1, pz - 2, px + 5, py - 1, pz + 8, 1);
            int z = pz + 3;
            // the frame in the x direction, interior (px .. px+1, py .. py+2), no corners
            for (int x = px; x <= px + 1; x++) {
                put(c, x, py - 1, z, 49, 0);
                put(c, x, py + 3, z, 49, 0);
            }
            for (int y = py; y <= py + 2; y++) {
                put(c, px - 1, y, z, 49, 0);
                put(c, px + 2, y, z, 49, 0);
            }
            give(c, 0, 259, 1, 0);
            click(5, px, py - 1, z, 1);
        }
        runPlan(c);
        if (i == 20) {
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(90, c.world);
            m.setPositionAndAngles(px + 0.5, py, pz + 3.5, 0.0F, 0.0F);
            c.world.addEntity(m);
            c.lines.add("pig i:" + c.i + " d:" + Long.toHexString(Double.doubleToRawLongBits(px + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) py))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(pz + 3.5)) + " f:0");
        }
        // the Nether as the last tick left it
        if (i >= 2) {
            c.lines.add("nstate i:" + (i - 1) + " l:" + ((java.util.concurrent.atomic.AtomicLong) fSeed.get(fRandom.get(nw))).get()
                    + " i:" + ((java.util.Set<?>) fPending.get(nw)).size() + " i:" + fLcg.getInt(nw));
        }
    }
}
