package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "portal" (D156): the Nether. The client lights a portal and walks into it; after the 80 ticks in the portal the
 * player changes dimension (the Respawn packet, a new chunk map, the destination's portal built by the PortalForcer, the
 * teleport the client answers), stands, walks out of the portal and back in (the portal cooldown), and travels home.
 *
 * <p>In the overworld an x-axis obsidian frame (no corners) stands on a stone floor three blocks in front of the player;
 * flint and steel is used on its bottom at tick 5. The client walks in along z at 0.25 per tick (from tick 8, 12 ticks) and
 * stands. Every client packet is recorded ({@code clientpkt}). The Nether's {@code World.random} (unseeded in vanilla), its
 * {@code randomTickLCG} and {@code ambientSoundCooldown} are pinned at tick 1 ({@code netherrandom l:}); after each tick the
 * Nether's state is recorded: {@code ntickstate i:tick l:randomSeed i:pendingTicks i:lcg}, {@code ntickorder i:tick (i:x
 * i:z i:identityHash)*} (its ticking chunks) and {@code nestate} (every entity but the players, as {@code estate}) - at the
 * start of the next iteration, labelled with the tick they describe. Blocks set are recorded as {@code setb}.
 * Ten ticks after the arrival a zombie pigman is made four blocks from the portal ({@code nmob i:tick i:57 d:x d:y d:z
 * f:yaw}); from 30 ticks after it the player holds a diamond sword and hits it every third tick while it is alive and near.
 */
class ScenarioPortal extends Scenario {
    /** Subclass hooks (ticks after the arrival in the Nether; -1: never): the player is killed, then the client asks to respawn
     * and sends nothing more; {@code spawnPig} false: no zombie pigman. */
    int killAt = -1, respawnAt = -1;
    boolean spawnPig = true;
    /** The debugging dump of the Nether at ticks 98 and 99 (it loads the Nether's chunks around the player: a subclass whose arrival is not at 100 turns it off). */
    boolean dumpNetherAt98 = true;
    boolean respawned = false;
    /** The client stands still after the answer to the arrival's teleport (subclass hook). */
    boolean standAfterArrival = false;

    /** Subclass hook at tick 60, the player standing in the portal (Nether column {@code nx}, {@code nz}): edits to the Nether. */
    void netherPrep(Ctx c, int nx, int nz) {
    }

    /** A box of blocks set in the Nether (flags 2), recorded as {@code nfill i:tick x0 y0 z0 x1 y1 z1 i:id}. */
    void nfill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        ServerWorld nw = c.server.worlds[1];
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) nw.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("nfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }
    int px, py, pz, cx, cz;
    int lastDim = 0;
    int phase = 0;
    int phaseStart = 0;
    double awayX, awayZ;
    int netherArrivals = 0;
    int pigId = -1;
    int arrival = 0;
    java.lang.reflect.Field fSeed, fPending, fLcg, fTicking, fRandom;

    boolean secondPlayer() {
        return false;
    }

    void setb(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("setb i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) setb(c, x, y, z, id, 0, 2);
    }

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void recordNether(Ctx c, int t) throws Exception {
        ServerWorld nw = c.server.worlds[1];
        c.lines.add("ntickstate i:" + t + " l:" + ((java.util.concurrent.atomic.AtomicLong) fSeed.get(fRandom.get(nw))).get()
                + " i:" + ((java.util.Set<?>) fPending.get(nw)).size() + " i:" + fLcg.getInt(nw));
        // the chunk cache: chunks held, and the unload queue in its iteration order
        java.lang.reflect.Field fu = Names.field(net.minecraft.server.world.chunk.ServerChunkCache.class, "chunksToUnload");
        fu.setAccessible(true);
        java.util.Set<?> queued = (java.util.Set<?>) fu.get(nw.chunkCache);
        StringBuilder uq = new StringBuilder("nunloadq i:" + t + " i:" + nw.chunkCache.size() + " i:" + queued.size());
        if (t >= 228) for (Object o : queued) { long v = (Long) o; uq.append(" i:").append((int) v).append(" i:").append((int) (v >> 32)); }
        c.lines.add(uq.toString());
        StringBuilder sb = new StringBuilder("ntickorder i:" + t);
        for (Object o : (java.util.Set<?>) fTicking.get(nw)) {
            net.minecraft.util.math.ChunkPos cp = (net.minecraft.util.math.ChunkPos) o;
            sb.append(" i:").append(cp.x).append(" i:").append(cp.z).append(" i:").append(System.identityHashCode(cp));
        }
        c.lines.add(sb.toString());
        for (Object o : nw.entities) {
            net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
            if (e instanceof net.minecraft.server.entity.living.player.ServerPlayerEntity) {
                if (EnbtProbe.pnbt(this)) EnbtProbe.recordPlayer(c.lines, "npnbt", t, e);
                continue;
            }
            StringBuilder es = new StringBuilder("nestate i:" + t + " i:" + e.networkId);
            for (double v : new double[]{e.x, e.y, e.z, e.velocityX, e.velocityY, e.velocityZ}) es.append(" d:").append(d(v));
            es.append(" f:").append(f(e.yaw)).append(" f:").append(f(e.pitch));
            if (e instanceof net.minecraft.entity.living.LivingEntity) {
                es.append(" f:").append(f(((net.minecraft.entity.living.LivingEntity) e).headYaw));
                java.lang.reflect.Field rf = Names.field(net.minecraft.entity.Entity.class, "random");
                rf.setAccessible(true);
                es.append(" l:").append(((java.util.concurrent.atomic.AtomicLong) fSeed.get(rf.get(e))).get());
            }
            c.lines.add(es.toString());
            EnbtProbe.record(c.lines, "nenbt", t, e);
        }
    }

    /** The Nether's blocks, metadata and block light in the 5 x 5 chunks around the player, as {@code ndump i:tick i:cx i:cz
     * x:blocks x:metadata x:light} (a debugging record for the first arrival). */
    void dumpNether(Ctx c, int t) {
        ServerWorld nw = c.server.worlds[1];
        int pcx = MathHelper.floor(c.p.x) >> 4, pcz = MathHelper.floor(c.p.z) >> 4;
        for (int cx = pcx - 2; cx <= pcx + 2; cx++)
            for (int cz = pcz - 2; cz <= pcz + 2; cz++) {
                StringBuilder b = new StringBuilder(), m = new StringBuilder(), l = new StringBuilder();
                for (int x = 0; x < 16; x++)
                    for (int z = 0; z < 16; z++)
                        for (int y = 0; y < 128; y++) {
                            int wx = cx * 16 + x, wz = cz * 16 + z;
                            int id = nw.getBlock(wx, y, wz) & 255;
                            b.append(Character.forDigit(id >> 4, 16)).append(Character.forDigit(id & 15, 16));
                            m.append(Character.forDigit(nw.getBlockMetadata(wx, y, wz) & 15, 16));
                            l.append(Character.forDigit(nw.getLight(net.minecraft.world.LightType.BLOCK, wx, y, wz) & 15, 16));
                        }
                c.lines.add("ndump i:" + t + " i:" + cx + " i:" + cz + " x:" + b + " x:" + m + " x:" + l);
            }
    }

    /** The direction away from the portal the player stands next to: perpendicular to its plane, to the player's side. */
    void computeAway(Ctx c) {
        net.minecraft.world.World w = c.server.worlds[c.p.dimension == -1 ? 1 : 0];
        int bx = MathHelper.floor(c.p.x), by = MathHelper.floor(c.p.y), bz = MathHelper.floor(c.p.z);
        int fx = bx, fz = bz;
        search:
        for (int ax = -2; ax <= 2; ax++)
            for (int az = -2; az <= 2; az++)
                for (int ay = -1; ay <= 2; ay++)
                    if (w.getBlock(bx + ax, by + ay, bz + az) == 90) {
                        fx = bx + ax;
                        fz = bz + az;
                        by = by + ay;
                        break search;
                    }
        if (w.getBlock(fx + 1, by, fz) == 90 || w.getBlock(fx - 1, by, fz) == 90) {
            awayX = 0;
            awayZ = c.p.z - (fz + 0.5) >= 0 ? 0.25 : -0.25;
        } else {
            awayZ = 0;
            awayX = c.p.x - (fx + 0.5) >= 0 ? 0.25 : -0.25;
        }
        c.lines.add("away d:" + d(awayX) + " d:" + d(awayZ));
    }

    /** The client's packet of this tick: it walks (dx, dz) from where the server has it. */
    void step(Ctx c, double dx, double dz, boolean ground) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x + dx, c.p.y, c.p.y + 1.62, c.p.z + dz, c.p.yaw, c.p.pitch, ground));
    }

    void before(Ctx c) throws Exception {
        // ChunkIo.waitUntilFinished() opens the probe's IO gate (PlayerProbe.drainIo) and leaves it open for the tick: the File IO
        // Thread then writes the queued saves while the server thread works, and the identity-hash order of the ticking set depends
        // on the machine's load (see ScenarioBoatride.before). The gate is closed again after the tick's setup, as ScenarioDims.before does.
        String gate = System.getProperty("oracle.iogate");
        beforeInner(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
    }

    void beforeInner(Ctx c) throws Exception {
        int i = c.i;
        // The server saves unloaded chunks on a "File IO Thread" that writes one per 10 ms; a chunk that is loaded again while
        // its save is still queued is read from the queue, else from the file, and the two differ in the order of the ticks it
        // schedules. The probe ticks faster than that thread writes (the Nether unloads 441 chunks), so the run would depend
        // on the clock: the queue is emptied before every tick (the chunks always come from the files). PlayerProbe.drainIo
        // now does this for every scenario (the probe's own ChunkIo); this call stays because it loads ChunkIo on this
        // thread at tick 1, which draws two identity hashes the kept goldens' tickorder records are built on.
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        if (i == 1) {
            // the Nether's unseeded fields, pinned; its listeners as the overworld's
            ServerWorld nw = c.server.worlds[1];
            fRandom = Names.field(net.minecraft.world.World.class, "random");
            fRandom.setAccessible(true);
            fSeed = java.util.Random.class.getDeclaredField("seed");
            fSeed.setAccessible(true);
            fPending = Names.field(ServerWorld.class, "scheduledTicksInOrder");
            fPending.setAccessible(true);
            fLcg = Names.field(net.minecraft.world.World.class, "randomTickLCG");
            fLcg.setAccessible(true);
            fTicking = Names.field(net.minecraft.world.World.class, "tickingChunks");
            fTicking.setAccessible(true);
            ((java.util.Random) fRandom.get(nw)).setSeed(77L);
            c.lines.add("netherrandom l:77");
            fLcg.setInt(nw, ServerProbe.TICK_LCG);
            java.lang.reflect.Field cool = Names.field(net.minecraft.world.World.class, "ambientSoundCooldown");
            cool.setAccessible(true);
            cool.setInt(nw, ServerProbe.TICK_SOUND_COOLDOWN);
            @SuppressWarnings("unchecked")
            java.util.List<Object> listeners = (java.util.List<Object>) Names.field(net.minecraft.world.World.class, "eventListeners").get(nw);
            listeners.add(new ServerProbe.ItemPinner());
            listeners.add(new PlayerProbe.AttrRecorder(c.lines, c.conn.tick));
            try {
                java.lang.reflect.Field itemRandom = Names.field(net.minecraft.item.Item.class, "random");
                itemRandom.setAccessible(true);
                itemRandom.set(null, new java.util.Random(145));
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("itemrandom l:145");
        } else {
            recordNether(c, i - 1);
            if (dumpNetherAt98 && (i == 98 || i == 99)) dumpNether(c, i - 1);
        }
        if (i == 1) {
            standStill(c);
            return;
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            cx = px;
            cz = pz + 3;
            fill(c, cx - 4, py - 3, cz - 3, cx + 5, py + 8, cz + 3, 0);
            fill(c, cx - 4, py - 3, cz - 3, cx + 5, py - 1, cz + 3, 1);
            // the frame along x: bottom row, sides, top; flint and steel on the bottom's top face
            fill(c, cx, py - 1, cz, cx + 1, py - 1, cz, 49);
            fill(c, cx - 1, py, cz, cx - 1, py + 2, cz, 49);
            fill(c, cx + 2, py, cz, cx + 2, py + 2, cz, 49);
            fill(c, cx, py + 3, cz, cx + 1, py + 3, cz, 49);
            c.p.inventory.items[0] = new ItemStack(259, 1, 0);
            c.lines.add("held i:2 i:259 i:1 i:0");
            c.p.inventory.items[1] = new ItemStack(276, 1, 0);
        }
        if (i == 5) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(cx, py - 1, cz, 1, 259, 1, 0, 0.5F, 1.0F, 0.5F));
        if (i == 60) netherPrep(c, MathHelper.floor(c.p.x / 8.0), MathHelper.floor(c.p.z / 8.0));
        // the client's movement
        int dim = c.p.dimension;
        boolean arrived = dim != lastDim;
        if (arrived) {
            lastDim = dim;
            phase = dim == -1 ? (netherArrivals++ == 0 ? 1 : 11) : 6;
            phaseStart = i;
            if (dim == -1) arrival = i;
            // the teleport of the arrival, answered where the server put the player
            step(c, 0, 0, false);
            return;
        }
        if (spawnPig && phase >= 1 && phase <= 5 && i == arrival + 30) selectSlot(c, 1);
        if (spawnPig && phase >= 1 && phase <= 5 && i >= arrival + 40 && (i - arrival) % 3 == 1 && i <= arrival + 70) {
            for (Object o : c.server.worlds[1].entities) {
                net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
                if (e.networkId == pigId && !e.removed) {
                    double ddx = e.x - c.p.x, ddy = e.y - c.p.y, ddz = e.z - c.p.z;
                    if (ddx * ddx + ddy * ddy + ddz * ddz < 20.0) interact(c, pigId, 1);
                }
            }
        }
        if (phase >= 1 && phase <= 5) {
            if (killAt >= 0 && i == arrival + killAt) {
                boolean took = c.p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
                c.lines.add("damaged z:" + (took ? 1 : 0));
            }
            if (respawnAt >= 0 && i == arrival + respawnAt) {
                // the client asks to respawn
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeByte(1);
                net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
                cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue(c.conn, c.lines, i, cs);
                respawned = true;
            }
        }
        if (respawned) return;
        if (standAfterArrival && phase == 1) {
            step(c, 0, 0, true);
            return;
        }
        double dx = 0, dz = 0;
        switch (phase) {
            case 0:
                if (i >= 8 && i < 20) dz = 0.25;
                break;
            case 1:
                if (i == phaseStart + 8) computeAway(c);
                if (i == phaseStart + 10 && spawnPig) {
                    // a zombie pigman four blocks away from the portal (not initialized), in the Nether
                    ServerWorld nw = c.server.worlds[1];
                    double sx = c.p.x + awayX * 16, sz = c.p.z + awayZ * 16, sy = c.p.y + 1.0;
                    net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(57, nw);
                    m.setPositionAndAngles(sx, sy, sz, 0.0F, 0.0F);
                    nw.addEntity(m);
                    pigId = m.networkId;
                    c.lines.add("nmob i:" + i + " i:57 d:" + d(sx) + " d:" + d(sy) + " d:" + d(sz) + " f:" + f(0.0F));
                }
                if (i >= phaseStart + 16) {
                    phase = 2;
                    phaseStart = i;
                }
                break;
            case 2:
                dx = awayX;
                dz = awayZ;
                if (i >= phaseStart + 12) {
                    phase = 3;
                    phaseStart = i;
                    dx = 0;
                    dz = 0;
                }
                break;
            case 3:
                if (i >= phaseStart + 14) {
                    phase = 4;
                    phaseStart = i;
                }
                break;
            case 4:
                dx = -awayX;
                dz = -awayZ;
                if (i >= phaseStart + 12) {
                    phase = 5;
                    phaseStart = i;
                    dx = 0;
                    dz = 0;
                }
                break;
            case 6:
                // home again: the cooldown runs out, then out of the portal and back in for a second trip
                if (i == phaseStart + 8) computeAway(c);
                if (i >= phaseStart + 16) {
                    phase = 7;
                    phaseStart = i;
                }
                break;
            case 7:
                dx = awayX;
                dz = awayZ;
                if (i >= phaseStart + 12) {
                    phase = 8;
                    phaseStart = i;
                    dx = 0;
                    dz = 0;
                }
                break;
            case 8:
                if (i >= phaseStart + 14) {
                    phase = 9;
                    phaseStart = i;
                }
                break;
            case 9:
                dx = -awayX;
                dz = -awayZ;
                if (i >= phaseStart + 12) {
                    phase = 10;
                    phaseStart = i;
                    dx = 0;
                    dz = 0;
                }
                break;
            default:
                break;
        }
        step(c, dx, dz, true);
    }
}
