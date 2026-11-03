package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.MathHelper;

/**
 * Base of the End scenarios of D163 (eyes of ender, the End portal, the third dimension, crystals, the dragon). It is
 * {@link Scenario} with the End world ({@code server.worlds[2]}) recorded like ScenarioPortal records the Nether: at tick 1
 * its unseeded {@code World.random} is pinned to 77 ({@code endrandom l:77}), its {@code randomTickLCG} and {@code
 * ambientSoundCooldown}; after every tick (recorded at the start of the next iteration, labelled with the tick it
 * describes) {@code xtickstate i:tick l:randomSeed i:pendingTicks i:lcg}, {@code xunloadq}, {@code xtickorder i:tick (i:x i:z
 * i:identityHash)*}, {@code xestate i:tick i:networkId d:x y z vx vy vz f:yaw pitch [f:headYaw l:randomSeed]} and {@code xadd
 * i:tick i:networkId} (every entity the End's list took). {@code Item.random} is pinned to 145 ({@code itemrandom}).
 *
 * <p>Recorded helpers: {@link #setb} (overworld, {@code setb}), {@link #xsetb} (End, {@code xsetb}), {@link #held}
 * ({@code held i:tick i:slot i:id i:count i:damage}), {@link #xmob} ({@code xmob}), {@link #click} (a use packet).
 */
abstract class ScenarioEnd extends Scenario {
    java.lang.reflect.Field fSeed, fPending, fLcg, fTicking, fRandom, fNs, fSpawnMap;

    /** The End spawner's chunk map is recorded after every tick ({@code xspawnorder i:tick (i:x i:z i:identityHash)*}, as for the
     * Nether's {@code nspawnorder}): a subclass whose End spawns mobs sets this. */
    boolean recordSpawnOrder = false;

    void spawnOrder(Ctx c, int tick) throws Exception {
        StringBuilder so = new StringBuilder("xspawnorder i:" + tick);
        for (Object o : ((java.util.Map<?, ?>) fSpawnMap.get(fNs.get(c.server.worlds[2]))).keySet()) {
            net.minecraft.util.math.ChunkPos cp = (net.minecraft.util.math.ChunkPos) o;
            so.append(" i:").append(cp.x).append(" i:").append(cp.z).append(" i:").append(System.identityHashCode(cp));
        }
        c.lines.add(so.toString());
    }

    /** The gamerule doMobSpawning set (all worlds share it), recorded as {@code xgamerule i:tick z:value}. */
    void mobSpawning(Ctx c, boolean on) {
        c.world.getGameRules().set("doMobSpawning", on ? "true" : "false");
        c.lines.add("xgamerule i:" + c.i + " z:" + (on ? 1 : 0));
    }

    boolean secondPlayer() {
        return false;
    }

    /** The scenario's script: called for every tick after the End world was pinned / recorded. */
    abstract void script(Ctx c) throws Exception;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void setb(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("setb i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void xsetb(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.server.worlds[2].setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("xsetb i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) setb(c, x, y, z, id, 0, 2);
    }

    /** A stack put into a hotbar slot of the player, recorded as {@code held}. */
    void held(Ctx c, int slot, int id, int count, int damage) {
        c.p.inventory.items[slot] = new ItemStack(id, count, damage);
        c.lines.add("held i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage);
    }

    /** A mob of an entity id made in the End, recorded as {@code xmob}; returns its network id. */
    int xmob(Ctx c, int kind, double x, double y, double z, float yaw, boolean init) throws Exception {
        ServerWorld xw = c.server.worlds[2];
        net.minecraft.entity.Entity e = net.minecraft.entity.Entities.create(kind, xw);
        e.setPositionAndAngles(x, y, z, yaw, 0.0F);
        if (init) ((net.minecraft.entity.living.mob.MobEntity) e).initialize(null);
        xw.addEntity(e);
        c.lines.add("xmob i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " i:" + (init ? 1 : 0));
        return e.networkId;
    }

    /** The entity with a network id in the End, or null. */
    net.minecraft.entity.Entity xentity(Ctx c, int networkId) {
        for (Object o : c.server.worlds[2].entities) {
            if (((net.minecraft.entity.Entity) o).networkId == networkId) return (net.minecraft.entity.Entity) o;
        }
        return null;
    }

    /** A use packet (a right-click) of the held stack on a block face ({@code face} 255: in the air). */
    void click(Ctx c, int x, int y, int z, int face, ItemStack held) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getDamage(), 0.5F, 1.0F, 0.5F));
    }

    /** The client's packet of this tick: a position, looking where {@code lookYaw} / {@code lookPitch} say (NaN: as the server has it). */
    float lookYaw = Float.NaN, lookPitch = Float.NaN;

    void step(Ctx c, double dx, double dz, boolean ground) throws Exception {
        float yaw = Float.isNaN(lookYaw) ? c.p.yaw : lookYaw;
        float pitch = Float.isNaN(lookPitch) ? c.p.pitch : lookPitch;
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x + dx, c.p.y, c.p.y + 1.62, c.p.z + dz, yaw, pitch, ground));
    }

    /** The first move packet of a client that stands (a move-only packet every tick after it). */
    void stand(Ctx c) throws Exception {
        standStill(c);
    }

    /** Turns the client towards the middle of an entity. */
    void lookAt(Ctx c, net.minecraft.entity.Entity e) {
        double dx = e.x - c.p.x, dy = (e.y + e.height / 2.0F) - (c.p.y + 1.62), dz = e.z - c.p.z;
        lookYaw = (float) (-Math.atan2(dx, dz) * 180.0 / Math.PI);
        lookPitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
    }

    /** Records what is added to the End's entity list ({@code xadd i:tick i:networkId}), in order. */
    static final class EndAdds implements net.minecraft.world.WorldEventListener {
        final java.util.List<String> lines;
        final int[] tick;

        EndAdds(java.util.List<String> lines, int[] tick) {
            this.lines = lines;
            this.tick = tick;
        }

        @Override public void notifyEntityAdded(net.minecraft.entity.Entity e) {
            lines.add("xadd i:" + tick[0] + " i:" + e.networkId);
        }
        @Override public void notifyBlockChanged(int x, int y, int z) {}
        @Override public void notifyLightChanged(int x, int y, int z) {}
        @Override public void notifyRegionChanged(int a, int b, int c, int d, int e, int f) {}
        @Override public void playSound(String n, double x, double y, double z, float v, float p) {}
        @Override public void playSound(net.minecraft.entity.living.player.PlayerEntity s, String n, double x, double y, double z, float v, float p) {}
        @Override public void addParticle(String t, double x, double y, double z, double a, double b, double c) {}
        @Override public void notifyEntityRemoved(net.minecraft.entity.Entity e) {}
        @Override public void playRecordMusic(String r, int x, int y, int z) {}
        @Override public void doGlobalEvent(int t, int x, int y, int z, int d) {}
        @Override public void doEvent(net.minecraft.entity.living.player.PlayerEntity s, int t, int x, int y, int z, int d) {}
        @Override public void updateBlockMiningProgress(int id, int x, int y, int z, int p) {}
    }

    void recordEnd(Ctx c, int t) throws Exception {
        ServerWorld xw = c.server.worlds[2];
        c.lines.add("xtickstate i:" + t + " l:" + ((java.util.concurrent.atomic.AtomicLong) fSeed.get(fRandom.get(xw))).get()
                + " i:" + ((java.util.Set<?>) fPending.get(xw)).size() + " i:" + fLcg.getInt(xw));
        java.lang.reflect.Field fu = Names.field(net.minecraft.server.world.chunk.ServerChunkCache.class, "chunksToUnload");
        fu.setAccessible(true);
        java.util.Set<?> queued = (java.util.Set<?>) fu.get(xw.chunkCache);
        StringBuilder uq = new StringBuilder("xunloadq i:" + t + " i:" + xw.chunkCache.size() + " i:" + queued.size());
        for (Object o : queued) { long v = (Long) o; uq.append(" i:").append((int) v).append(" i:").append((int) (v >> 32)); }
        c.lines.add(uq.toString());
        StringBuilder sb = new StringBuilder("xtickorder i:" + t);
        for (Object o : (java.util.Set<?>) fTicking.get(xw)) {
            net.minecraft.util.math.ChunkPos cp = (net.minecraft.util.math.ChunkPos) o;
            sb.append(" i:").append(cp.x).append(" i:").append(cp.z).append(" i:").append(System.identityHashCode(cp));
        }
        c.lines.add(sb.toString());
        for (Object o : xw.entities) {
            net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
            if (e instanceof net.minecraft.server.entity.living.player.ServerPlayerEntity) {
                if (EnbtProbe.pnbt(this)) EnbtProbe.recordPlayer(c.lines, "xpnbt", t, e);
                continue;
            }
            StringBuilder es = new StringBuilder("xestate i:" + t + " i:" + e.networkId);
            for (double v : new double[]{e.x, e.y, e.z, e.velocityX, e.velocityY, e.velocityZ}) es.append(" d:").append(d(v));
            es.append(" f:").append(f(e.yaw)).append(" f:").append(f(e.pitch));
            if (e instanceof net.minecraft.entity.living.LivingEntity) {
                es.append(" f:").append(f(((net.minecraft.entity.living.LivingEntity) e).headYaw));
                java.lang.reflect.Field rf = Names.field(net.minecraft.entity.Entity.class, "random");
                rf.setAccessible(true);
                es.append(" l:").append(((java.util.concurrent.atomic.AtomicLong) fSeed.get(rf.get(e))).get());
            }
            c.lines.add(es.toString());
            EnbtProbe.record(c.lines, "xenbt", t, e);
            if (e instanceof net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity) {
                // the dragon's own fields: its point, the wings, the flags, and the seven parts' positions
                net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity dr = (net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity) e;
                StringBuilder ds = new StringBuilder("xdragon i:" + t + " i:" + e.networkId + " d:" + d(dr.targetX) + " d:" + d(dr.targetY) + " d:" + d(dr.targetZ)
                        + " f:" + f(dr.wingPosition) + " f:" + f(dr.lastWingPosition) + " z:" + (dr.needsNewTarget ? 1 : 0) + " z:" + (dr.restrictMovement ? 1 : 0)
                        + " i:" + dr.latestSegment + " i:" + dr.ticksSinceDeath);
                ds.append(" f:").append(f(dr.getHealth()));
                for (net.minecraft.entity.Entity part : dr.parts) ds.append(" d:").append(d(part.x)).append(" d:").append(d(part.y)).append(" d:").append(d(part.z));
                c.lines.add(ds.toString());
            }
        }
    }

    /** The End's blocks and metadata in the chunk range around a chunk, as {@code xdump i:tick i:cx i:cz x:blocks x:metadata} (debugging). */
    void dumpEnd(Ctx c, int t, int pcx, int pcz, int radius) {
        ServerWorld xw = c.server.worlds[2];
        for (int cx = pcx - radius; cx <= pcx + radius; cx++)
            for (int cz = pcz - radius; cz <= pcz + radius; cz++) {
                StringBuilder b = new StringBuilder(), m = new StringBuilder();
                for (int x = 0; x < 16; x++)
                    for (int z = 0; z < 16; z++)
                        for (int y = 0; y < 128; y++) {
                            int wx = cx * 16 + x, wz = cz * 16 + z;
                            int id = xw.getBlock(wx, y, wz) & 255;
                            b.append(Character.forDigit(id >> 4, 16)).append(Character.forDigit(id & 15, 16));
                            m.append(Character.forDigit(xw.getBlockMetadata(wx, y, wz) & 15, 16));
                        }
                c.lines.add("xdump i:" + t + " i:" + cx + " i:" + cz + " x:" + b + " x:" + m);
            }
    }

    int[] dumpAt = {};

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
        // the probe's File IO thread discipline (see ScenarioPortal.before)
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        if (i == 1) {
            ServerWorld xw = c.server.worlds[2];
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
            fNs = Names.field(net.minecraft.server.world.ServerWorld.class, "naturalSpawner");
            fNs.setAccessible(true);
            fSpawnMap = Names.field(net.minecraft.world.NaturalSpawner.class, "mobSpawningChunks");
            fSpawnMap.setAccessible(true);
            ((java.util.Random) fRandom.get(xw)).setSeed(77L);
            c.lines.add("endrandom l:77");
            fLcg.setInt(xw, ServerProbe.TICK_LCG);
            java.lang.reflect.Field cool = Names.field(net.minecraft.world.World.class, "ambientSoundCooldown");
            cool.setAccessible(true);
            cool.setInt(xw, ServerProbe.TICK_SOUND_COOLDOWN);
            @SuppressWarnings("unchecked")
            java.util.List<Object> listeners = (java.util.List<Object>) Names.field(net.minecraft.world.World.class, "eventListeners").get(xw);
            listeners.add(new ServerProbe.ItemPinner());
            listeners.add(new PlayerProbe.AttrRecorder(c.lines, c.conn.tick));
            listeners.add(new EndAdds(c.lines, c.conn.tick));
            try {
                java.lang.reflect.Field itemRandom = Names.field(net.minecraft.item.Item.class, "random");
                itemRandom.setAccessible(true);
                itemRandom.set(null, new java.util.Random(145));
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("itemrandom l:145");
        } else {
            recordEnd(c, i - 1);
            if (recordSpawnOrder) spawnOrder(c, i - 1);
            for (int t : dumpAt) if (t == i - 1) dumpEnd(c, t, 6, 0, 2);
        }
        script(c);
    }
}
